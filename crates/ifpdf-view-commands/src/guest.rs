//! The one path of extensions and the border between the
//! interface's wire types ([`ifpdf_view_extension`]) and View's own: one function a type.
//!
//! [`Registrar::guest`] registers every guest, built-in or outside, as proxies: a command whose
//! settings go to [`wire::Request::Run`], a tool made once per window that forwards its events with
//! the window's number. The session tells its guests of a window's new document, page, frame and
//! closing ([`Session::tell_guests`]). A guest lives behind a lock, one call at a time; one that
//! fails (a panic, a failure [`wire::STOPPED`], an answer out of place) is stopped for the session.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use ifpdf_view_drawing::PaintNames;
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Guest, Reach};
use serde_json::Value;

use crate::extension::{
    Aim, Button, CheckGroup, CheckSpec, Content, Extension, Invocation, KeyEvent, Mark, MenuEntry,
    Overlay, PagePoint, PointerEvent, PointerKind, PointerShape, Registrar, Reply, SettingNote,
    Shape, Space, Style, Text, Tool, ToolContext, ToolSpec, ToolView,
};
use crate::frame_tool::FrameDrag;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Checker, CommandId, Icon, MenuId, MenuPlace, Runner, Spec, ToolbarPlace};
use crate::remarks::{undisturbed, undisturbed_lines};
use crate::session::held_frame::Finder;
use crate::session::{RunContext, Session, WindowId};
use crate::texts::{Language, TextKey};
use crate::units::Units;
use crate::view_kinds::ViewKind;
use crate::{ENGLISH_TEXTS, ERROR_CODES, Error, LANGUAGES, RUSSIAN_TEXTS, TOOL_PICK};

mod border;
mod check;
mod finder;
mod fits;
mod format;
mod native;
pub(crate) mod neighbors;
mod panel;
mod query;
pub(crate) use query::values as reading_values;
mod readers;
mod switch;
pub(crate) use border::Border;
use border::Stop;
use check::{GuestCheck, GuestField, GuestMode, own_field};
use finder::GuestFinder;
pub(crate) use fits::{CanvasRead, canvas as canvas_fits};
pub(crate) use format::{Again, Format, QUESTION_MOST, ReaderFile, asked, claims, command_alone};
use panel::GuestPanel;
pub use query::Before;
#[cfg(test)]
pub(crate) use query::inks as told_inks;
use query::look;
pub(crate) use query::{Shared, listed_inks};
pub(crate) use readers::{IDLE, Readers};

/// What makes a guest again, for each job of its finders:
/// a built-in guest's `make`.
pub type GuestMaker = Arc<dyn Fn() -> Box<dyn Guest> + Send + Sync>;

/// The most an extension's settings take, as JSON: 64 KiB.
pub const SETTINGS_MAX: usize = 64 * 1024;

/// The first words of ids an outside extension may never begin with, besides those of every id
/// registered before it: View's own, and the leads of the text keys View makes of an id
/// (`command-<id>`, `tool-<id>`, `check-<id>`, `panel-<id>`, `error-<code>`,
/// `extension-<id>-about`), so that an outside guest's own prefix of texts never covers them.
const VIEW_PREFIXES: [&str; 9] = [
    "view",
    "app",
    "window",
    "command",
    "tool",
    "check",
    "panel",
    "error",
    "extension",
];

/// Where a guest comes from: View's own; a module's, a crate compiled into a program that takes
/// View as a library; or an outside one (always signed: an
/// unsigned one never reaches the registrar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    BuiltIn,
    Module,
    Outside,
}

impl Origin {
    /// It is compiled into the program, View's or a module's: what it may do beyond an outside one
    /// goes by this. What View's own tables give goes by [`Origin::BuiltIn`] alone.
    pub fn native(self) -> bool {
        self != Origin::Outside
    }
}

/// The argument names a guest's texts may use: an outside one's, those of its own tables. A native
/// one's are one set for all, View's tables' and every module's, read at the call: a text of one
/// passes in another's answer, whichever registered first.
pub(crate) type Names = Arc<RwLock<BTreeSet<&'static str>>>;
/// The hints of the commands' checkboxes ([`crate::registry::Spec::hint`]), by the command's id.
pub(crate) type Hints = Arc<RwLock<BTreeMap<&'static str, &'static str>>>;

/// The argument names of View's own tables.
pub(crate) fn view_names() -> BTreeSet<&'static str> {
    let mut names = BTreeSet::new();
    names_of(ENGLISH_TEXTS, &mut names);
    names_of(RUSSIAN_TEXTS, &mut names);
    names
}

/// The field an extension gives for an opacity, an ink's ([`wire::Request::InkOpacity`]) or the one a
/// printing method brings ([`wire::Request::MethodOpacity`]).
#[derive(Clone, Debug, PartialEq)]
pub struct OpacityField {
    /// What sets the number, put at `key`.
    pub run: Invocation,
    pub key: String,
    pub tip: Option<Text>,
    /// The steps of Up and Down, without and with Shift.
    pub step: [f64; 2],
}

/// A guest's page of settings ([`wire::SettingsTabDecl`]): its id, its title and where it stands.
pub(crate) struct GuestTab {
    pub(crate) id: &'static str,
    pub(crate) title: Text,
    pub(crate) place: wire::SettingsPlace,
}

impl GuestTab {
    /// The tab of the window it shows in: one of its own, or View's Color tab.
    pub(crate) fn shown_as(&self) -> crate::SettingsTab {
        match self.place {
            wire::SettingsPlace::Page | wire::SettingsPlace::Tab => {
                crate::SettingsTab::Module(self.id)
            }
            wire::SettingsPlace::Color => crate::SettingsTab::Color,
        }
    }
}

/// A registered guest: its declaration's identity, the guest behind its lock and whether it is
/// stopped.
pub struct Hosted {
    id: &'static str,
    origin: Origin,
    about: wire::About,
    guest: Mutex<Box<dyn Guest>>,
    /// Shared with the border of its own part.
    stopped: Stop,
    /// A module registered an own part beside it ([`Registrar::guest_module_with`]).
    own_part: bool,
    /// It brings modes of the window ([`wire::Declaration::modes`]).
    modes: bool,
    /// The ids of its tools.
    tools: Vec<String>,
    /// The ids of its checks.
    checks: Vec<String>,
    /// Its finders: their pieces of a page are planned again after its tool is shown.
    finders: Vec<Finder>,
    names: Names,
    hints: Hints,
    /// The error codes it may fail with.
    codes: ErrorCodes,
    /// The windows' pages whose search its finders ended, by document; a run of one of its
    /// commands makes them due again.
    searched: Mutex<std::collections::HashSet<(u64, crate::view::DocumentId, usize)>>,
    /// The pieces its finders read since its last command, each with its window
    /// ([`finder::GuestFinder::piece_key`]), and whether it was planned again since: it is told so
    /// once, and the next time ends its reading.
    read: Mutex<std::collections::HashMap<(u64, u64), bool>>,
    /// It shows marks whatever the tool ([`wire::Declaration::marks`]).
    marks: bool,
    /// It gives the Size Gauge sizes ([`wire::Declaration::sizes`]).
    sizes: bool,
    /// It has buttons for the comment chosen in Comments ([`wire::Declaration::comment_buttons`]).
    comment_buttons: bool,
    /// It lets an opacity be set, an ink's and a printing method's ([`wire::Declaration::opacity`]).
    opacity: bool,
    /// The ids of its commands.
    commands: Vec<String>,
    /// Its pages of settings ([`wire::Declaration::settings_tabs`]).
    tabs: Vec<GuestTab>,
    /// The calls that may have changed its state: what its finders' pop-ups depend on.
    changes: std::sync::atomic::AtomicUsize,
    /// The icons of its answers kept for the process, counted: at most [`ICONS_MAX`].
    icons: std::sync::atomic::AtomicUsize,
    /// What reads its settings from its old keys.
    before: Option<Before>,
    /// What refuses it while it is off ([`Session::extension_on`]), for the jobs of its formats'
    /// readers.
    off: Mutex<Option<Error>>,
    /// Beside `off`, for a look that takes no lock: stored after it and under its lock.
    is_off: std::sync::atomic::AtomicBool,
    /// The SHA-256 of an outside guest's component; zeros for a native one.
    component: [u8; 32],
}

impl Hosted {
    pub fn id(&self) -> &'static str {
        self.id
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// Who it is, as it declared.
    pub fn about(&self) -> &wire::About {
        &self.about
    }

    /// Its pages of settings, in the order it declared them.
    pub(crate) fn tabs(&self) -> &[GuestTab] {
        &self.tabs
    }

    /// Why it is stopped, if it is.
    pub fn stopped(&self) -> Option<String> {
        self.stopped.get().map(|stopped| stopped.reason)
    }

    /// Whether it is, its own part and its attendant with it: a look that takes no lock.
    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.is()
    }

    /// The border of an extension with a module's own part beside it or a mode of the window: once
    /// it is stopped, its work ends ([`Session::end_stopped`]). None for any other extension.
    pub(crate) fn ended_border(&self) -> Option<Border> {
        (self.own_part || self.modes).then(|| self.border())
    }

    /// The border around its own part, which its stop is one with.
    pub(crate) fn border(&self) -> Border {
        Border {
            id: self.id,
            stop: self.stopped.clone(),
        }
    }

    /// What the guest says of a failure, as View shows it: an outside one's words cut
    /// ([`wire::cut_reason`]), a native one's whole, each run of characters that disturb them a space.
    fn told(&self, words: String) -> String {
        match self.origin {
            Origin::Outside => wire::cut_reason(&words),
            Origin::BuiltIn | Origin::Module => undisturbed(words),
        }
    }

    /// What the guest is stopped for, as View keeps and logs it: an outside one's words cut
    /// ([`wire::cut_reason`]), a native one's as they are. The reason a native one is stopped
    /// for is whole in the log line alone: it is kept and shown cut too ([`Stop::set`]).
    fn words(&self, words: String) -> String {
        match self.origin {
            Origin::Outside => wire::cut_reason(&words),
            Origin::BuiltIn | Origin::Module => words,
        }
    }

    /// Stops the guest for the session, the first reason kept.
    fn stop(&self, reason: String) {
        self.stop_in("guest", reason);
    }

    /// [`Hosted::stop`] in the call named `call`.
    fn stop_in(&self, call: &str, reason: String) {
        self.stopped.set(self.id, call, self.words(reason));
    }

    /// The switch as the session has it: off with the refusal `off`.
    pub(crate) fn set_off(&self, off: Option<Error>) {
        let mut held = self.off.lock().unwrap_or_else(PoisonError::into_inner);
        let is = off.is_some();
        *held = off;
        (self.is_off).store(is, std::sync::atomic::Ordering::Release);
    }

    /// Whether nothing may be asked of it now, with no lock: what the threads of a maker ask as they
    /// compute. Who saw it finds why by [`Hosted::refusal`].
    fn refuses(&self) -> bool {
        self.is_off.load(std::sync::atomic::Ordering::Acquire) || self.stopped.is()
    }

    /// Its finders' searches of a window's pages that ended are due again.
    pub(crate) fn search_anew(&self, window: WindowId) {
        (self.searched.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(shown, ..)| *shown != window.0);
    }

    /// Why nothing may be asked of it now: off, or stopped.
    pub(crate) fn refusal(&self) -> Option<Error> {
        let off = (self.off.lock()).unwrap_or_else(PoisonError::into_inner);
        (off.clone()).or_else(|| (self.stopped().is_some()).then(|| self.stopped_error()))
    }

    fn stopped_error(&self) -> Error {
        self.stopped.error(self.id)
    }

    /// Stops the guest for an answer out of place and gives the error of it.
    fn wrong(&self, request: &str) -> Error {
        self.stop(format!("an answer out of place to `{request}`"));
        self.stopped_error()
    }

    /// The check of its own `command` in `window`'s menu, asked of it (`Declaration::checked`):
    /// none while it is stopped or its call fails; another answer stops it.
    fn checked(&self, session: &Session, window: WindowId, command: &str) -> Option<bool> {
        if self.stopped().is_some() {
            return None;
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Checked {
            window: window.0,
            command: command.to_string(),
        };
        match self.call(&mut reach, request) {
            Ok(wire::Response::Checked(on)) => Some(on),
            Ok(_) => {
                self.stop("an answer out of place to `checked`".to_string());
                None
            }
            Err(error) => {
                tracing::warn!(extension = self.id, %error, "extension's check failed");
                None
            }
        }
    }

    /// A command's effects, every one checked before View does any: browsing is a native
    /// guest's alone (an outside one has no network) and of an address [`browsable`], in the
    /// window the command ran in; so is running a command of View's, one [`runnable`]; the
    /// clipboard and a place shown are a native guest's alone, a place of a page the document
    /// has, its tool the guest's own; a check put on is a native guest's alone, its own; an
    /// ink's opacity and a printing method's are of the guest that declared them, 1 to 99 percent;
    /// making documents anew is of a guest that makes PDFs; the paints of a page left out are a
    /// native guest's alone, of a page the document has.
    /// A refused effect stops the guest; an ink not listed stops nothing.
    fn effects(
        &self,
        cx: &mut RunContext<'_>,
        window: Option<WindowId>,
        ran: &crate::Invocation,
        effects: Vec<wire::Effect>,
    ) -> Result<(), Error> {
        let id = ran.id.as_str();
        let mut requests = Vec::new();
        let mut deeds = Vec::new();
        let mut copied = None;
        let mut shown = Vec::new();
        let mut checked = Vec::new();
        let mut taken = Vec::new();
        let mut opacities = Vec::new();
        let mut brought = Vec::new();
        let mut remakes = false;
        let mut answers = Vec::new();
        let (mut removed, mut adds, mut own_window) = (Vec::new(), false, None);
        let mut profiles = Vec::new();
        let mut on_open = Vec::new();
        let mut left_out = Vec::new();
        for effect in effects {
            let refused = match (&effect, self.origin) {
                (wire::Effect::Copy { .. }, Origin::Outside) => {
                    Some("an outside extension asks to copy")
                }
                (wire::Effect::SimulationProfile { .. }, Origin::Outside) => {
                    Some("an outside extension asks to give a profile")
                }
                (wire::Effect::SimulationOnOpen { .. }, Origin::Outside) => {
                    Some("an outside extension asks to give a profile for the files opened")
                }
                (wire::Effect::Show { .. }, Origin::Outside) => {
                    Some("an outside extension asks to show a place")
                }
                (wire::Effect::Check { .. }, Origin::Outside) => {
                    Some("an outside extension asks to put a check on")
                }
                (wire::Effect::SizeTaken { .. }, Origin::Outside) => {
                    Some("an outside extension asks to take a given size")
                }
                (wire::Effect::LeftOut { .. }, Origin::Outside) => {
                    Some("an outside extension asks to leave objects of a page out")
                }
                _ => None,
            };
            if let Some(refused) = refused {
                self.stop(refused.to_string());
                return Err(self.stopped_error());
            }
            match effect {
                wire::Effect::Run { command } => {
                    let refused = match (self.origin, runnable(&command)) {
                        (Origin::Outside, _) => "an outside extension asks to run a command",
                        (_, Err(refused)) => refused,
                        (_, Ok(deed)) => {
                            let window =
                                window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                            deeds.push((window, deed));
                            continue;
                        }
                    };
                    self.stop(refused.to_string());
                    return Err(self.stopped_error());
                }
                wire::Effect::Copy { text } => copied = Some(text),
                wire::Effect::SimulationProfile { given } => {
                    let window = window
                        .filter(|window| {
                            let view = cx.session().view(*window);
                            view.is_some_and(|view| view.document.is_some())
                        })
                        .ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    profiles.push((window, given));
                }
                wire::Effect::SimulationOnOpen { given, files } => on_open.push((given, files)),
                wire::Effect::LeftOut {
                    document,
                    page,
                    paints,
                } => {
                    let (window, shown, pages) = window
                        .and_then(|window| {
                            let view = cx.session().view(window)?;
                            Some((window, view.document?.0, view.pages))
                        })
                        .ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    let set = match paints {
                        None => None,
                        Some(paints) => match paints.of::<PaintNames>() {
                            Some(names) => Some((names.clone(), paints)),
                            None => {
                                self.stop(
                                    "paints to leave out that are not `PaintNames` of the engine \
                                     View is built with"
                                        .to_string(),
                                );
                                return Err(self.stopped_error());
                            }
                        },
                    };
                    // The pages of a document that is gone are no longer known.
                    if shown == document && !(1..=pages).contains(&page) {
                        self.stop("a page off the document to leave paints out of".to_string());
                        return Err(self.stopped_error());
                    }
                    left_out.push((window, document, page, set));
                }
                wire::Effect::Show { page, rect, tool } => {
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    let pages = (cx.session().view(window))
                        .filter(|view| view.document.is_some())
                        .map_or(0, |view| view.pages);
                    let tool = match tool {
                        Some(tool) => match self.tools.iter().find(|own| **own == tool) {
                            Some(own) => Some(own.clone()),
                            None => {
                                self.stop("a tool not its own to show a place with".to_string());
                                return Err(self.stopped_error());
                            }
                        },
                        None => None,
                    };
                    if !(1..=pages).contains(&page) || rect.iter().any(|side| !side.is_finite()) {
                        self.stop("a place off the document to show".to_string());
                        return Err(self.stopped_error());
                    }
                    let [left, bottom, right, top] = rect;
                    let rect = crate::PageRect {
                        page,
                        left: left.min(right),
                        bottom: bottom.min(top),
                        right: left.max(right),
                        top: bottom.max(top),
                    };
                    shown.push((window, tool, rect));
                }
                wire::Effect::Check { check } => {
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    if !self.checks.contains(&check) {
                        self.stop("a check not its own to put on".to_string());
                        return Err(self.stopped_error());
                    }
                    checked.push((window, check));
                }
                wire::Effect::SizeTaken { id: size } => {
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    taken.push((window, size));
                }
                wire::Effect::Opacity { ink, percent } => {
                    let refused = if !self.opacity {
                        Some("an ink's opacity, which it does not declare")
                    } else if percent.is_some_and(|percent| !(1..=99).contains(&percent)) {
                        Some("an opacity of an ink outside 1 to 99 percent")
                    } else {
                        None
                    };
                    if let Some(refused) = refused {
                        self.stop(refused.to_string());
                        return Err(self.stopped_error());
                    }
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    if let Some(view) = cx.session().view(window) {
                        view.inks().known(&ink)?;
                    }
                    opacities.push((window, ink, percent));
                }
                wire::Effect::MethodOpacity { method, percent } => {
                    let refused = if !self.opacity {
                        Some("a printing method's opacity, which it does not declare")
                    } else if !(1..=99).contains(&percent) {
                        Some("an opacity of a printing method outside 1 to 99 percent")
                    } else {
                        None
                    };
                    if let Some(refused) = refused {
                        self.stop(refused.to_string());
                        return Err(self.stopped_error());
                    }
                    brought.push((method, percent));
                }
                wire::Effect::Remake => {
                    self.makes_pdfs(cx.session())?;
                    remakes = true;
                }
                wire::Effect::RemakeFile { answer } => {
                    // One about a document of pages may be longer, and it is judged by what the
                    // extension gives: it need not know that its document went meanwhile.
                    let pages = self.gives_pages(cx.session());
                    if !pages {
                        self.makes_pdfs(cx.session())?;
                    }
                    let made = window.is_some_and(|window| cx.session().made_by(window, self.id));
                    let (most, told) = match pages && !made {
                        true => (wire::SHEETS_ABOUT_MAX, "64 KiB"),
                        false => (wire::ABOUT_MAX, "4 KiB"),
                    };
                    if answer.to_string().len() > most {
                        self.stop(format!("an answer about a file over {told}"));
                        return Err(self.stopped_error());
                    }
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    answers.push((window, answer));
                }
                effect @ (wire::Effect::AddFile | wire::Effect::RemoveFile { .. }) => {
                    if !self.gives_pages(cx.session()) {
                        let reason = "files of a document of pages, and it has no format of them";
                        self.stop(reason.to_string());
                        return Err(self.stopped_error());
                    }
                    let window =
                        window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                    match effect {
                        wire::Effect::RemoveFile { file } => removed.push(file),
                        _ => adds = true,
                    }
                    own_window = Some(window);
                }
                wire::Effect::Browse { address } => {
                    let refused = match (self.origin, browsable(&address, Browses::Guest)) {
                        (Origin::Outside, _) => "an outside extension asks to browse",
                        (_, false) => "an address View does not browse",
                        (_, true) => {
                            let window =
                                window.ok_or_else(|| Error::new("command.window").arg("id", id))?;
                            requests.push(crate::WindowRequest::Browse { window, address });
                            continue;
                        }
                    };
                    self.stop(refused.to_string());
                    return Err(self.stopped_error());
                }
            }
        }
        requests.into_iter().for_each(|request| cx.request(request));
        for (window, deed) in deeds {
            deed.run(cx.session(), window);
        }
        if let Some(text) = copied {
            cx.session().copy(text);
        }
        for (window, tool, rect) in shown {
            (cx.session()).show_place(window, tool.as_deref(), rect, ran.clone());
        }
        for (window, check) in checked {
            cx.session().put_check_on(window, &check);
        }
        for (window, size) in taken {
            self.tell_taken(cx, window, &size);
        }
        for (window, ink, percent) in opacities {
            if let Some(mut inks) = cx.session().take_inks(window) {
                let before = inks.clone();
                inks.set_opacity(&ink, percent);
                let changed = inks != before;
                cx.session().put_inks(window, inks, changed);
            }
        }
        for (method, percent) in brought {
            cx.session().change_methods(|methods| {
                if let Some(method) = methods.named(&method) {
                    methods.set(&method, crate::methods::Brought::Percent(percent));
                }
            });
        }
        for (window, given) in profiles {
            match given {
                Some(file) => (cx.session()).give_profile(window, self.id, file.name, file.icc),
                None => cx.session().take_back_profile(window, self.id),
            }
        }
        for (given, files) in on_open {
            match given {
                Some(file) => (cx.session()).give_on_open(self.id, file.name, file.icc, files),
                None => cx.session().take_back_on_open(self.id),
            }
        }
        for (window, document, page, set) in left_out {
            (cx.session()).leave_out(window, self.id, document, page, set);
        }
        if remakes {
            let (session, jobs) = cx.session_and_jobs();
            session.remake(self.id, jobs);
        }
        if let Some(window) = own_window {
            // What was taken away and the answer make one document.
            if !removed.is_empty() && cx.session().describes(window, self.id) {
                let answer = answers.pop().map(|(_, answer)| answer);
                answers.clear();
                let (session, jobs) = cx.session_and_jobs();
                session.remove_files(window, self.id, (&removed, answer), jobs);
            }
            let asks = adds.then(|| cx.session().wants_file(window, self.id));
            if let Some(request) = asks.flatten() {
                cx.request(request);
            }
        }
        for (window, answer) in answers {
            let (session, jobs) = cx.session_and_jobs();
            session.remake_file(window, self.id, answer, jobs);
        }
        Ok(())
    }

    /// What it asks about a file ([`wire::Request::Question`]); an answer out of place stops it.
    fn file_question(
        &self,
        session: &Session,
        about: Value,
        draft: Option<wire::Draft>,
    ) -> Option<crate::FileQuestion> {
        if self.refuses() {
            return None;
        }
        let mut reach = Look {
            id: self.id,
            session,
        };
        let request = wire::Request::Question { about, draft };
        let ask = match self.call(&mut reach, request) {
            Ok(wire::Response::Question(ask)) => ask?,
            Ok(_) => {
                self.wrong("question");
                return None;
            }
            Err(error) => {
                tracing::warn!(extension = self.id, %error, "extension's question failed");
                return None;
            }
        };
        let shown = fits::file_question(&ask, &self.commands).and_then(|()| {
            let text = |text: Option<wire::Text>| text.map(|text| self.text(text)).transpose();
            let run = ask.run.map(|run| self.invocation(run)).transpose();
            Ok(crate::FileQuestion {
                title: self.text(ask.title)?,
                note: text(ask.note)?,
                choices: (ask.choices.into_iter())
                    .map(|choice| Ok((self.text(choice.label)?, text(choice.result)?)))
                    .collect::<Result<_, String>>()?,
                chosen: ask.chosen,
                number: match ask.number {
                    Some(number) => Some(crate::FileNumber {
                        label: self.text(number.label)?,
                        value: number.value,
                        decimals: number.decimals,
                        range: number.range,
                        about: text(number.about)?,
                    }),
                    None => None,
                },
                refused: text(ask.refused)?,
                run: run.map_err(|error| error.to_string())?,
            })
        });
        (shown.map_err(|reason| self.stop(reason))).ok()
    }

    /// Whether a format of its own gives pages.
    fn gives_pages(&self, session: &Session) -> bool {
        let mut own = (session.formats.iter()).filter(|format| format.extension() == self.id);
        own.any(|format| !format.gives_pdf())
    }

    /// Stops the extension unless a format of its own gives PDFs: it asked for documents made anew.
    fn makes_pdfs(&self, session: &Session) -> Result<(), Error> {
        let mut own = (session.formats.iter()).filter(|format| format.extension() == self.id);
        if own.any(format::Format::gives_pdf) {
            return Ok(());
        }
        self.stop("documents made anew, of which it makes none".to_string());
        Err(self.stopped_error())
    }

    /// The field it gives for the opacity `request` asks about ([`wire::Request::InkOpacity`],
    /// [`wire::Request::MethodOpacity`]); none where it gives none or its call fails. An answer out
    /// of place, a command it does not declare or a text not its own stop it; [`wire::Response::Done`]
    /// to the second is of an extension that does not know it, and gives none.
    fn opacity_field(&self, session: &Session, request: wire::Request) -> Option<OpacityField> {
        let mut reach = Look {
            id: self.id,
            session,
        };
        let of_method = matches!(request, wire::Request::MethodOpacity { .. });
        let name = if of_method {
            "method_opacity"
        } else {
            "ink_opacity"
        };
        let content = match self.call(&mut reach, request) {
            Ok(wire::Response::Content(content)) => content?,
            Ok(wire::Response::Done) if of_method => return None,
            Ok(_) => {
                self.wrong(name);
                return None;
            }
            Err(error) => {
                tracing::warn!(extension = self.id, %error, "extension's opacity field failed");
                return None;
            }
        };
        match self.opacity_of(content, name) {
            Ok(field) => field,
            Err(reason) => {
                self.stop(reason);
                None
            }
        }
    }

    /// What View takes of a field for an opacity, the answer to `request`: none of an amount not
    /// enabled.
    fn opacity_of(
        &self,
        content: wire::Content,
        request: &str,
    ) -> Result<Option<OpacityField>, String> {
        let wrong = || format!("an answer out of place to `{request}`");
        let wire::Content::Stepped { amount, step } = content else {
            return Err(wrong());
        };
        let wire::Content::Amount {
            decimals,
            tip,
            run,
            key,
            enabled,
            length,
            range,
            ..
        } = *amount
        else {
            return Err(wrong());
        };
        fits::range(range, &length)?;
        if !enabled {
            return Ok(None);
        }
        let steps = step.iter().all(|step| step.is_finite() && *step >= 1.0);
        if decimals != 0 || !steps || !run.settings.is_object() {
            return Err(wrong());
        }
        // Not by [`Hosted::invocation`], which lets a native guest run anything.
        if !self.commands.contains(&run.id) {
            return Err(format!(
                "`{}`, no command it declares, in its answer to `{request}`",
                run.id
            ));
        }
        Ok(Some(OpacityField {
            run: Invocation {
                id: run.id,
                settings: run.settings,
            },
            key,
            tip: tip.map(|tip| self.text(tip)).transpose()?,
            step,
        }))
    }

    /// Tells each other extension that gives sizes, and is on, which given size a command took for
    /// the one in effect in `window` ([`wire::Request::SizeTaken`]), within the command's run. A
    /// failure is its own alone.
    fn tell_taken(&self, cx: &mut RunContext<'_>, window: WindowId, size: &Option<String>) {
        let session = cx.session();
        let givers: Vec<_> = (session.listing.guests.iter())
            .filter(|hosted| hosted.gives(session, self.id))
            .cloned()
            .collect();
        for giver in givers {
            let request = wire::Request::SizeTaken {
                window: window.0,
                id: size.clone(),
            };
            let error = match giver.call(&mut Act { id: giver.id, cx }, request) {
                Ok(wire::Response::Done) => continue,
                Ok(_) => giver.wrong("size_taken"),
                Err(error) => error,
            };
            tracing::warn!(extension = giver.id, %error, "extension's news failed");
        }
    }

    /// It gives sizes to `asking`, another, now: on, not stopped.
    fn gives(&self, session: &Session, asking: &str) -> bool {
        self.sizes && self.id != asking && session.extension_on(self.id) && self.stopped().is_none()
    }

    /// Its table of sizes ([`wire::Request::Sizes`]); none where its call fails. A query it may not
    /// ask meanwhile, an answer out of place, a text or an invocation not its own stop it.
    fn size_table(&self, session: &Session) -> Option<wire::SizeTable> {
        let mut reach = Give {
            look: Look {
                id: self.id,
                session,
            },
            strayed: false,
        };
        let answer = self.call(&mut reach, wire::Request::Sizes);
        if reach.strayed {
            self.stop("a query it may not ask while it gives its sizes".to_string());
            return None;
        }
        match answer {
            Ok(wire::Response::Sizes(table)) => match self.gives_its_own(&table) {
                Ok(()) => return Some(table),
                Err(reason) => self.stop(reason),
            },
            Ok(_) => {
                self.wrong("sizes");
            }
            Err(error) => tracing::warn!(extension = self.id, %error, "extension's sizes failed"),
        }
        None
    }

    /// Refuses a table of a text or an invocation the guest may not use.
    fn gives_its_own(&self, table: &wire::SizeTable) -> Result<(), String> {
        for tab in &table.tabs {
            self.text(tab.name.clone())?;
            self.invocation(tab.choose.clone())
                .map_err(|error| error.to_string())?;
            for size in &tab.rows {
                self.text(size.name.clone())?;
                self.text(size.measured.clone())?;
                self.contents(size.about.clone(), Stands::default())?;
            }
        }
        Ok(())
    }

    /// One call: refused while stopped; a panic or a failure [`wire::STOPPED`] stops the guest.
    fn call(&self, reach: &mut dyn Reach, request: wire::Request) -> Result<wire::Response, Error> {
        if self.stopped().is_some() {
            return Err(self.stopped_error());
        }
        if !reads(&request) {
            (self.changes).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        // The line of a stop names the call: only an own part's extension has one.
        let name = self.own_part.then(|| called(&request));
        let mut guest = self.guest.lock().unwrap_or_else(PoisonError::into_inner);
        let outcome = catch_unwind(AssertUnwindSafe(|| guest.handle(reach, request)));
        match outcome {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(failure)) if failure.key == wire::STOPPED => {
                let reason = (failure.args.iter())
                    .find(|(name, _)| name == "reason")
                    .map_or_else(|| failure.to_string(), |(_, value)| value.clone());
                self.stop(reason);
                Err(self.stopped_error())
            }
            Ok(Err(failure)) => Err(self.error(failure)),
            Err(payload) => {
                let reason = crate::jobs::panic_message(payload.as_ref());
                self.stop_in(name.as_deref().unwrap_or("guest"), reason);
                Err(self.stopped_error())
            }
        }
    }

    /// A guest's failure as View's error: its code and argument names from its tables, the first
    /// of each name, else `extension.failed` with the failure as its reason.
    fn error(&self, failure: wire::Failure) -> Error {
        let failed = || {
            Error::new("extension.failed")
                .arg("id", self.id)
                .arg("reason", self.told(failure.to_string()))
        };
        let Some(code) = self.codes.get(&failure.key) else {
            return failed();
        };
        let mut error = Error::new(code);
        let names = self.names.read().unwrap_or_else(PoisonError::into_inner);
        for (name, value) in &failure.args {
            let Some(name) = names.get(name.as_str()) else {
                return failed();
            };
            if error.get(name).is_none() {
                error = error.arg(name, self.told(value.clone()));
            }
        }
        error
    }

    /// A failure that is of the guest's own words: its code of its own tables (a native guest may name
    /// View's codes too, which are none of its own), its argument names those a text of its may use.
    /// A built-in extension has no tables: its own codes are View's that begin with its id without
    /// `view.` (`dxf.broken` of `view.dxf`).
    fn own_error(&self, failure: &wire::Failure) -> Option<Error> {
        let named = (self.id.strip_prefix("view.")).filter(|_| self.origin == Origin::BuiltIn);
        let among = (named.and_then(|name| failure.key.strip_prefix(name)))
            .is_some_and(|rest| rest.starts_with('.'));
        let own = among || self.codes.own(&failure.key);
        let error = own.then(|| self.error(failure.clone()))?;
        (error.code == failure.key).then_some(error)
    }

    /// A guest's invocation as View's: the one check of what a guest may run, at every place a
    /// wire invocation becomes View's (a reply's run, a menu entry, a toggle, a tool's `twice`).
    /// A native guest runs anything. An outside one runs only its own commands (ids under
    /// `<id>.`) and, of View's, `tool.pick` of the Hand or of one of its own tools; anything else
    /// (another extension's command, View's others) is `extension.outside`, naming what it named.
    fn invocation(&self, run: wire::Invocation) -> Result<Invocation, Error> {
        if self.origin == Origin::Outside {
            let own = |name: &str| (name.strip_prefix(self.id)).is_some_and(|r| r.starts_with('.'));
            let picks = (run.settings.get("id").and_then(Value::as_str))
                .is_some_and(|tool| tool == crate::viewing::HAND || own(tool));
            if !(own(&run.id) || (run.id == TOOL_PICK.as_str() && picks)) {
                return Err(Error::new("extension.outside")
                    .arg("id", self.id)
                    .arg("name", &run.id));
            }
        }
        Ok(Invocation {
            id: run.id,
            settings: run.settings,
        })
    }

    /// A text of the guest as View's; an argument name outside its tables refuses it.
    fn text(&self, text: wire::Text) -> Result<Text, String> {
        let names = self.names.read().unwrap_or_else(PoisonError::into_inner);
        text_of(&names, text)
    }

    /// A guest's content as View draws it; [`wire::Content::Navigator`] is refused, the overview
    /// being the core's, but in a panel ([`Hosted::fill`]).
    fn content(&self, content: wire::Content) -> Result<Content, String> {
        self.fill(content, Stands::default())
    }

    /// What a row runs as the pointer comes over it and leaves it.
    fn hover(&self, hover: wire::Hover) -> Result<crate::Hover, String> {
        let run = |run| self.invocation(run).map_err(|error| error.to_string());
        Ok(crate::Hover {
            enter: run(hover.enter)?,
            leave: run(hover.leave)?,
        })
    }

    /// A guest's content as View draws it, where it stands: a [`wire::Content::Navigator`] is filled
    /// by the core's overview, and refused where there is none.
    fn fill(&self, content: wire::Content, stands: Stands<'_>) -> Result<Content, String> {
        use wire::Content as W;
        let text = |text| self.text(text);
        let run = |run| self.invocation(run).map_err(|error| error.to_string());
        let maybe = |text: Option<wire::Text>| text.map(|text| self.text(text)).transpose();
        let boxed =
            |content: Box<wire::Content>| self.fill(*content, stands.deeper()).map(Box::new);
        let pair = |(label, invocation): (wire::Text, wire::Invocation)| -> Result<_, String> {
            Ok((self.text(label)?, run(invocation)?))
        };
        Ok(match content {
            W::Label(label) => Content::Label(text(label)?),
            W::Value { label, value } => Content::Value {
                label: text(label)?,
                value: text(value)?,
            },
            W::Toggle {
                label,
                on,
                run: invocation,
                enabled,
            } => Content::Toggle {
                label: text(label)?,
                on,
                // The interface's checkbox has none: the command brings it.
                hint: (self.hints.read().unwrap_or_else(PoisonError::into_inner))
                    .get(invocation.id.as_str())
                    .map(|hint| Text::Key(TextKey::message(*hint))),
                run: run(invocation)?,
                enabled,
            },
            W::Button {
                label,
                run: invocation,
                enabled,
                tip,
            } => Content::Button {
                label: text(label)?,
                run: run(invocation)?,
                enabled,
                tip: maybe(tip)?,
            },
            W::MainButton(button) => {
                let main = stands.main().ok_or(
                    "a main button that is no item of its own in a panel: in a row, in a line \
                     beside what is no button, in a tool's options",
                )?;
                if main.replace(true) {
                    return Err("two main buttons in one panel".to_string());
                }
                Content::MainButton {
                    label: text(button.label)?,
                    run: run(button.run)?,
                    enabled: button.enabled,
                    tip: maybe(button.tip)?,
                }
            }
            W::List(contents) => Content::List(self.contents(contents, stands)?),
            // The core's overview: its panel fills it.
            W::Navigator => {
                let panel = stands.in_panel().ok_or("a picture of the core's")?;
                let own = |page| ViewKind::Navigator(page).into();
                (panel.navigator)().map_or_else(|| Content::List(Vec::new()), own)
            }
            W::Picture {
                id,
                image,
                ratio,
                name,
            } => {
                if self.origin == Origin::Outside {
                    return Err("a picture of an outside extension".to_string());
                }
                let panel = stands.in_panel().ok_or("a picture out of a panel")?;
                if panel.pictures.borrow().contains(&id) {
                    return Err(format!("two pictures `{id}` in one panel"));
                }
                panel.pictures.borrow_mut().push(id.clone());
                Content::Picture(crate::PanelPicture {
                    panel: panel.id.to_string(),
                    id,
                    image,
                    ratio: fits::ratio(ratio),
                    name: text(name)?,
                })
            }
            W::Canvas { id, ratio, name } => {
                let panel = stands.in_panel().ok_or("a canvas out of a panel")?;
                if self.origin == Origin::Outside {
                    return Err("a canvas of an outside extension".to_string());
                }
                if panel.pictures.borrow().contains(&id) {
                    return Err(format!("two pictures or canvases `{id}` in one panel"));
                }
                panel.pictures.borrow_mut().push(id.clone());
                let canvas = crate::PanelCanvas {
                    panel: panel.id.to_string(),
                    key: (panel.canvas)(&id)?,
                    id,
                    ratio: fits::ratio(ratio),
                    name: text(name)?,
                };
                ViewKind::Canvas(canvas).into()
            }
            W::Lines {
                label,
                value,
                run: invocation,
                key,
                focus,
            } => {
                if !matches!(stands.panel, Some(Within::Panel(_))) {
                    return Err("a field of several lines out of a panel's list".to_string());
                }
                Content::Lines {
                    label: text(label)?,
                    value,
                    run: run(invocation)?,
                    key,
                    focus,
                }
            }
            // Of the drawer of Comments, [`Hosted::shown`] takes it before it comes here.
            W::CommentButtons(_) => {
                return Err("the place of a comment's buttons out of Comments".to_string());
            }
            // Where one may stand, [`Hosted::panel`] takes it before it comes here.
            W::Rows { id, .. } => {
                return Err(match stands.in_panel() {
                    Some(panel) if panel.drawer => {
                        format!("the long list `{id}` deeper than the top list of its drawer")
                    }
                    _ => format!("the long list `{id}` out of a drawer"),
                });
            }
            W::Slider {
                label,
                at,
                text: shown,
                ends: [low, high],
                run: invocation,
                key,
                max,
            } => Content::Slider {
                label: text(label)?,
                at: fits::slider(at, max)?,
                text: text(shown)?,
                ends: [pair(low)?, pair(high)?],
                run: run(invocation)?,
                key,
                max,
            },
            W::Stepped { amount, step } => Content::Stepped {
                amount: boxed(amount)?,
                step,
            },
            W::ZoomRow { at, text: label } => {
                let text = text(label)?;
                ViewKind::ZoomRow { at, text }.into()
            }
            W::Swatch {
                color,
                label,
                run: invocation,
            } => Content::Swatch {
                color,
                label: text(label)?,
                run: invocation.map(run).transpose()?,
            },
            W::Row {
                items,
                selected,
                dimmed,
                tooltip,
                run: invocation,
                context,
                tree,
                hover,
            } => Content::Row {
                items: self.row_items(items, stands)?,
                selected,
                dimmed,
                tooltip: maybe(tooltip)?,
                run: invocation.map(run).transpose()?,
                context: context.map(run).transpose()?,
                tree: tree.map(tree_item),
                hover: hover.map(|hover| self.hover(hover)).transpose()?,
                stop: None,
            },
            // Where one may stand, [`Hosted::list_row`] takes it before it comes here.
            W::LayerRow { .. } => {
                return Err("a layer's row out of the list of Structure".to_string());
            }
            W::Heading {
                text: heading,
                tip,
                right,
                button,
            } => Content::Heading {
                text: text(heading)?,
                tip: maybe(tip)?,
                right: maybe(right)?,
                button: button.map(pair).transpose()?,
            },
            W::Middle(line) => Content::Middle(text(line)?),
            W::Tipped { label, tip, remove } => Content::Tipped {
                label: text(label)?,
                tip: text(tip)?,
                remove: remove.map(boxed).transpose()?,
            },
            W::Name(name) => Content::Name(text(name)?),
            W::Detail { name, value, wrong } => Content::Detail {
                name: text(name)?,
                value: text(value)?,
                wrong,
            },
            W::Buttons {
                depth,
                first,
                second,
            } => Content::Buttons {
                depth,
                first: pair(first)?,
                second: second.map(pair).transpose()?,
            },
            W::Places {
                depth,
                turn,
                page,
                rect,
                right,
                copy,
            } => {
                let near = stands
                    .near
                    .ok_or("the buttons of a place out of a panel and of a check")?;
                if rect.iter().any(|side| !side.is_finite()) {
                    return Err("a place with a side that is no number".to_string());
                }
                let turn_of = |of: wire::Turn| -> Result<_, String> {
                    if !(1..=of.count).contains(&of.at) {
                        return Err(format!("the place {} of {}", of.at, of.count));
                    }
                    Ok(crate::PlaceTurn {
                        at: of.at,
                        count: of.count,
                        more: false,
                        previous: run(of.previous)?,
                        next: run(of.next)?,
                    })
                };
                ViewKind::Places {
                    depth,
                    turn: turn.map(turn_of).transpose()?,
                    zoom: crate::viewing::zoom_place_run(page, rect),
                    near,
                    right: right.into_iter().map(pair).collect::<Result<_, _>>()?,
                    copy: copy.map(run).transpose()?,
                }
                .into()
            }
            W::Eye {
                label,
                on,
                run: invocation,
                enabled,
            } => Content::Eye {
                label: text(label)?,
                on,
                run: run(invocation)?,
                enabled,
            },
            W::Fold {
                depth,
                folded,
                run: invocation,
                label,
            } => Content::Fold {
                depth,
                folded,
                run: invocation.map(run).transpose()?,
                label: text(label)?,
            },
            W::Mark { icon: mark, label } => Content::Mark {
                icon: self.icon(mark),
                label: text(label)?,
                level: wire::Level::Note,
            },
            W::Meter {
                text: reading,
                area,
            } => ViewKind::Meter {
                text: text(reading)?,
                area: maybe(area)?,
            }
            .into(),
            W::Cells(cells) => Content::Cells {
                texts: self.texts(cells)?,
                original: false,
            },
            W::Rule => Content::Rule,
            W::Part { text: part, mark } => Content::Part {
                text: text(part)?,
                mark: match mark {
                    Some((mark, tip)) => Some((self.icon(mark), text(tip)?)),
                    None => None,
                },
            },
            W::Braille { label, cells } => ViewKind::Braille {
                label: text(label)?,
                cells: cells.into_iter().map(braille_cell).collect(),
            }
            .into(),
            W::Note(note) => Content::Note(text(note)?),
            W::Under {
                text: under,
                run: invocation,
            } => Content::Whole(text(under)?).under(&run(invocation)?),
            W::Warning(warning) => Content::Warning(text(warning)?),
            W::Facts {
                lead,
                name,
                warn,
                right,
                lines,
            } => Content::Facts {
                lead: match lead {
                    wire::Lead::Swatch(color) => crate::Lead::Swatch(color),
                    wire::Lead::Bare => crate::Lead::Bare,
                },
                name: text(name)?,
                warn,
                right: maybe(right)?,
                lines: (lines.into_iter())
                    .map(|line| self.fact(line))
                    .collect::<Result<_, _>>()?,
            },
            W::Group {
                title,
                folded,
                run: invocation,
                side,
                content,
            } => Content::Group {
                title: text(title)?,
                folded,
                run: run(invocation)?,
                side: side.map(boxed).transpose()?,
                content: Box::new(self.fill(*content, stands.grouped())?),
            },
            W::Choice {
                label,
                options,
                chosen,
            } => Content::Choice {
                label: text(label)?,
                options: (options.into_iter()).map(pair).collect::<Result<_, _>>()?,
                chosen,
            },
            W::Tool {
                icon: mark,
                label,
                tip,
                on,
                run: invocation,
            } => Content::Tool {
                icon: self.icon(mark),
                label: text(label)?,
                tip: text(tip)?,
                on,
                run: run(invocation)?,
            },
            W::Line(left, right) => {
                // The main button and a gray one stand there as each would alone.
                let stands = match (&*left, &*right) {
                    (W::MainButton(_), W::Button { .. }) | (W::Button { .. }, W::MainButton(_)) => {
                        stands
                    }
                    _ => stands.deeper(),
                };
                let side = |side: Box<wire::Content>| self.fill(*side, stands).map(Box::new);
                Content::Line(side(left)?, side(right)?)
            }
            W::Amount {
                label,
                value,
                decimals,
                unit,
                tip,
                run: invocation,
                key,
                enabled,
                length,
                range,
                check,
            } => Content::Amount {
                label: text(label)?,
                value,
                decimals,
                unit: text(unit)?,
                tip: maybe(tip)?,
                run: run(invocation)?,
                key,
                enabled,
                range: fits::range(range, &length)?,
                length: length.map(length_field),
                check: match check {
                    Some((on, invocation)) => Some((on, invocation.map(run).transpose()?)),
                    None => None,
                },
            },
            W::Count {
                label,
                value,
                unit,
                run: invocation,
                key,
            } => Content::Count {
                label: text(label)?,
                value,
                unit: text(unit)?,
                run: run(invocation)?,
                key,
            },
            W::Press {
                icon: mark,
                label,
                run: invocation,
                on,
                enabled,
            } => Content::Press {
                icon: self.icon(mark),
                label: text(label)?,
                run: run(invocation)?,
                on,
                enabled,
            },
            W::Graph(graph) => Content::Graph(crate::Graph {
                label: text(graph.label)?,
                axes: {
                    let [across, up] = graph.axes;
                    [text(across)?, text(up)?]
                },
                most: graph.most,
                line: graph.line,
                marks: (graph.marks.into_iter())
                    .map(|mark| -> Result<_, String> {
                        Ok(crate::GraphMark {
                            at: mark.at,
                            up: mark.up,
                            least: mark.least,
                            most: mark.most,
                            shown: mark.shown,
                            run: run(mark.run)?,
                            key: mark.key,
                        })
                    })
                    .collect::<Result<_, _>>()?,
                dots: graph.dots,
                lines: (graph.lines.into_iter())
                    .map(|line| -> Result<_, String> {
                        Ok(crate::GraphLine {
                            name: text(line.name)?,
                            color: line.color,
                            at: line.at,
                        })
                    })
                    .collect::<Result<_, _>>()?,
            }),
            W::Colors {
                label,
                before,
                options,
                chosen,
            } => Content::Colors {
                label: text(label)?,
                before: before.map(boxed).transpose()?,
                options: (options.into_iter())
                    .map(|(name, rgb, invocation)| -> Result<_, String> {
                        Ok((text(name)?, rgb, run(invocation)?))
                    })
                    .collect::<Result<_, _>>()?,
                chosen,
            },
            W::Pick {
                label,
                options,
                chosen,
            } => Content::Pick {
                label: text(label)?,
                options: self.pick_options(options)?,
                chosen,
            },
            W::Entry {
                label,
                list,
                value,
                takes,
                rows,
                tabs,
                run: invocation,
                key,
                wide,
                entered,
                focus,
            } => Content::Entry {
                label: text(label)?,
                list: text(list)?,
                value: text(value)?,
                takes: match takes {
                    wire::Takes::Length { unit } => crate::Takes::Length { unit: units(unit) },
                    wire::Takes::Words => crate::Takes::Words,
                    wire::Takes::Angle { empty } => crate::Takes::Angle { empty: run(empty)? },
                },
                rows: (rows.into_iter())
                    .map(|rows| self.entry_rows(rows))
                    .collect::<Result<_, _>>()?,
                tabs: match tabs {
                    Some(tabs) if tabs.chosen >= tabs.tabs.len().max(1) => {
                        return Err("an entry's chosen tab past its tabs".to_string());
                    }
                    Some(tabs) => Some(crate::EntryTabs {
                        tabs: (tabs.tabs.into_iter())
                            .map(|tab| -> Result<_, String> {
                                Ok(crate::EntryTab {
                                    label: text(tab.label)?,
                                    run: run(tab.run)?,
                                    rows: self.entry_rows(tab.rows)?,
                                })
                            })
                            .collect::<Result<_, _>>()?,
                        chosen: tabs.chosen,
                    }),
                    None => None,
                },
                run: run(invocation)?,
                key,
                wide,
                entered,
                focus: focus && !matches!(stands.panel, Some(Within::ViewTab)),
            },
            W::Setting {
                label,
                control,
                note,
            } => Content::Setting {
                label: text(label)?,
                control: boxed(control)?,
                // A guest does not say whether its note is a state: it is an explanation.
                note: maybe(note)?.map(SettingNote::About),
            },
            W::Bar {
                needed,
                last,
                under,
            } => Content::Bar {
                needed: self.contents(needed, stands.deeper())?,
                last: last.map(boxed).transpose()?,
                under: self.contents(under, stands.deeper())?,
            },
            W::Link {
                label,
                tip,
                run: invocation,
            } => Content::Link {
                label: text(label)?,
                tip: text(tip)?,
                run: run(invocation)?,
            },
            // Where it may stand, [`Hosted::shown`] takes it before it comes here.
            W::TwoLines(_) => {
                return Err("a name of two lines that is no item of a row".to_string());
            }
            W::Controls(controls) => {
                if !matches!(stands.panel, Some(Within::Panel(_) | Within::Group(_))) {
                    return Err(ALONE.to_string());
                }
                Content::Controls(self.controls(controls)?)
            }
            W::Pinned(_) => {
                return Err(
                    "a head and a foot that stay, and not as the whole content of a \
                            drawer, a source or a work"
                        .to_string(),
                );
            }
            W::Tree(nodes) => {
                fits::tree(&nodes)?;
                Content::Tree(self.nodes(nodes, stands.deeper())?)
            }
        })
    }

    /// The items of a row that stands at `stands`.
    fn row_items(
        &self,
        items: Vec<wire::Content>,
        stands: Stands<'_>,
    ) -> Result<Vec<Content>, String> {
        let mut named = false;
        let item = |item| match item {
            wire::Content::TwoLines(_) if std::mem::replace(&mut named, true) => {
                Err("two names of two lines in one row".to_string())
            }
            wire::Content::TwoLines(_) if stands.row.is_some_and(|row| !row.tall) => Err(
                "a name of two lines in a long list whose rows are of one: `RowLines::Two`"
                    .to_string(),
            ),
            wire::Content::TwoLines(lines) => Ok(Content::TwoLines {
                name: self.text(lines.name)?,
                more: lines.more.map(|more| self.text(more)).transpose()?,
            }),
            wire::Content::Controls(_) if stands.row.is_some() || stands.in_panel().is_none() => {
                Err(ALONE.to_string())
            }
            wire::Content::Controls(controls) => Ok(Content::Controls(self.controls(controls)?)),
            wire::Content::Picture { .. } if self.origin == Origin::Outside => {
                Err("a picture of an outside extension".to_string())
            }
            // An item of such a row itself is still, so its `id` may repeat; deeper it would be live.
            wire::Content::Picture {
                id,
                image,
                ratio,
                name,
            } => {
                let row = (stands.row).ok_or("a picture in a row that is of no long list")?;
                Ok(Content::Picture(crate::PanelPicture {
                    panel: row.panel.to_string(),
                    id,
                    image,
                    ratio: fits::ratio(ratio),
                    name: self.text(name)?,
                }))
            }
            item => self.fill(item, stands.deeper()),
        };
        items.into_iter().map(item).collect()
    }

    /// A tree's nodes as View's, the tree's bounds checked ([`fits::tree`]).
    fn nodes(
        &self,
        nodes: Vec<wire::TreeNode>,
        stands: Stands<'_>,
    ) -> Result<Vec<crate::extension::TreeNode>, String> {
        (nodes.into_iter())
            .map(|node| {
                Ok(crate::extension::TreeNode {
                    content: self.fill(node.content, stands)?,
                    children: self.nodes(node.children, stands)?,
                })
            })
            .collect()
    }

    fn contents(
        &self,
        contents: Vec<wire::Content>,
        stands: Stands<'_>,
    ) -> Result<Vec<Content>, String> {
        let fill = |content| self.fill(content, stands);
        contents.into_iter().map(fill).collect()
    }

    fn texts(&self, texts: Vec<wire::Text>) -> Result<Vec<Text>, String> {
        texts.into_iter().map(|text| self.text(text)).collect()
    }

    fn fact(&self, fact: wire::Fact) -> Result<crate::Fact, String> {
        Ok(match fact {
            wire::Fact::Line { name, value, warn } => crate::Fact::Line {
                name: self.text(name)?,
                value: self.text(value)?,
                warn,
            },
            wire::Fact::Table { heads, rows } => crate::Fact::Table {
                heads: self.texts(heads)?,
                rows: (rows.into_iter())
                    .map(|row| self.texts(row))
                    .collect::<Result<_, _>>()?,
            },
        })
    }

    fn pick_options(
        &self,
        options: Vec<wire::PickOption>,
    ) -> Result<Vec<crate::PickOption>, String> {
        (options.into_iter())
            .map(|option| {
                Ok(crate::PickOption {
                    name: self.text(option.name)?,
                    note: self.text(option.note)?,
                    enabled: option.enabled,
                    run: self
                        .invocation(option.run)
                        .map_err(|error| error.to_string())?,
                })
            })
            .collect()
    }

    /// Controls side by side, at least one.
    fn controls(&self, controls: wire::kinds::Controls) -> Result<Vec<crate::Control>, String> {
        use wire::kinds::{Control, Typed};
        let text = |text| self.text(text);
        let run = |run| self.invocation(run).map_err(|error| error.to_string());
        if controls.controls.is_empty() {
            return Err("controls side by side with no control".to_string());
        }
        let control = |control| {
            Ok(match control {
                Control::Pick(pick) => crate::Control::Pick {
                    label: text(pick.label)?,
                    options: self.pick_options(pick.options)?,
                    chosen: pick.chosen,
                },
                Control::Number(number) => crate::Control::Number {
                    label: text(number.label)?,
                    before: number.before.map(text).transpose()?,
                    value: match number.value {
                        Typed::Number(number) => crate::NumberShown::Number(number),
                        Typed::Text(text) => crate::NumberShown::Text(text),
                    },
                    unit: text(number.unit)?,
                    decimals: number.decimals,
                    range: fits::range(number.range, &number.length)?,
                    length: number.length.map(length_field),
                    run: run(number.run)?,
                    key: number.key,
                },
                Control::Words(words) => crate::Control::Words {
                    label: text(words.label)?,
                    value: text(words.value)?,
                    rows: (words.rows.into_iter())
                        .map(|rows| self.entry_rows(rows))
                        .collect::<Result<_, _>>()?,
                    run: run(words.run)?,
                    key: words.key,
                },
                _ => return Err("a control this View does not know".to_string()),
            })
        };
        controls.controls.into_iter().map(control).collect()
    }

    fn entry_rows(&self, rows: Vec<wire::EntryRow>) -> Result<Vec<crate::EntryRow>, String> {
        (rows.into_iter())
            .map(|row| {
                Ok(crate::EntryRow {
                    label: self.text(row.label)?,
                    note: row.note.map(|note| self.text(note)).transpose()?,
                    chosen: row.chosen,
                    run: self
                        .invocation(row.run)
                        .map_err(|error| error.to_string())?,
                })
            })
            .collect()
    }

    fn mark(&self, mark: wire::Mark) -> Result<Mark, String> {
        fits::mark(&mark)?;
        let shape = match mark.shape {
            wire::Shape::Line(from, to) => Shape::Line(from, to),
            wire::Shape::Lines(lines) => Shape::Lines(lines),
            wire::Shape::Rectangle {
                left,
                bottom,
                right,
                top,
            } => Shape::Rectangle {
                left,
                bottom,
                right,
                top,
            },
            wire::Shape::Polygon(points) => Shape::Polygon(points),
            wire::Shape::Label { at, from, lines } => Shape::Label {
                at,
                from,
                lines: self.texts(lines)?,
            },
            wire::Shape::Number { at, n } => Shape::Number { at, n },
            wire::Shape::Band {
                from,
                to,
                angle,
                fading,
            } => Shape::Band {
                from,
                to,
                angle,
                fading,
            },
            wire::Shape::Ring { at } => Shape::Ring { at },
            wire::Shape::Frame { corners, strong } => Shape::Frame { corners, strong },
        };
        Ok(Mark {
            space: match mark.space {
                wire::Space::Page(page) => Space::Page(page),
                wire::Space::Surface => Space::Surface,
            },
            shape,
            style: match mark.style {
                wire::Style::Guide => Style::Guide,
                wire::Style::Measure => Style::Measure,
                wire::Style::Selection => Style::Selection,
                wire::Style::Warning => Style::Warning,
                wire::Style::Color(rgb) => Style::Color(rgb),
                wire::Style::Dashed(rgb) => Style::Dashed(rgb),
            },
        })
    }

    /// A guest's answer of tags as View's.
    fn tags(&self, response: wire::Response) -> Result<Vec<crate::extension::Tag>, String> {
        let wire::Response::Tags(tags) = response else {
            return Err("an answer out of place to `tags`".to_string());
        };
        (tags.into_iter())
            .map(|tag| {
                fits::tag(&tag)?;
                Ok(crate::extension::Tag {
                    corners: tag.corners,
                    page: tag.page,
                    rows: self.content(tag.rows)?,
                    color: tag.color,
                    wrong: tag.wrong,
                    first: tag.first,
                    series: false,
                })
            })
            .collect()
    }

    /// A guest's pop-up as View's.
    fn popup(&self, popup: wire::Popup) -> Result<crate::extension::Popup, String> {
        fits::popup(&popup)?;
        Ok(crate::extension::Popup {
            rows: self.content(popup.rows)?,
            width: popup.width,
            target: popup.target,
            clear: popup.clear,
        })
    }

    /// A guest's menu as View's; one with no entries is none.
    fn thing_menu(
        &self,
        menu: wire::ThingMenu,
    ) -> Result<Option<crate::extension::ThingMenu>, String> {
        fits::thing_menu(&menu)?;
        let (entries, of) = (self.entries(menu.entries)?, menu.of);
        Ok((!entries.is_empty()).then_some(crate::extension::ThingMenu { entries, of }))
    }

    fn reply(&self, reply: wire::Reply) -> Result<Reply, String> {
        Ok(match reply {
            wire::Reply::Ignored => Reply::Ignored,
            wire::Reply::Handled => Reply::Handled,
            wire::Reply::Run(run) => {
                Reply::Run(self.invocation(run).map_err(|error| error.to_string())?)
            }
            wire::Reply::Menu(entries) => Reply::Menu(self.entries(entries)?),
            wire::Reply::Nudged { at, run } => {
                fits::nudged(at)?;
                let run = run.map(|run| self.invocation(run)).transpose();
                Reply::Nudged {
                    at,
                    run: run.map_err(|error| error.to_string())?,
                }
            }
            // A pick answers View's picker alone ([`wire::Request::Pick`]).
            wire::Reply::Pick { .. } => return Err("a pick out of place to an event".to_string()),
        })
    }

    fn entries(&self, entries: Vec<wire::MenuEntry>) -> Result<Vec<MenuEntry>, String> {
        (entries.into_iter())
            .map(|entry| self.entry(entry))
            .collect()
    }

    fn entry(&self, entry: wire::MenuEntry) -> Result<MenuEntry, String> {
        Ok(match entry {
            wire::MenuEntry::Run {
                label,
                run,
                checked,
                swatch,
            } => MenuEntry::Run {
                label: self.text(label)?,
                run: self.invocation(run).map_err(|error| error.to_string())?,
                checked,
                swatch,
            },
            wire::MenuEntry::Submenu { label, entries } => MenuEntry::Submenu {
                label: self.text(label)?,
                entries: self.entries(entries)?,
            },
            wire::MenuEntry::Separator => MenuEntry::Separator,
        })
    }
}

/// View's unit of the interface's.
pub(crate) fn units(unit: wire::Unit) -> Units {
    match unit {
        wire::Unit::Millimeters => Units::Millimeters,
        wire::Unit::Inches => Units::Inches,
        wire::Unit::Points => Units::Points,
    }
}

/// The longest path of an icon in a guest's answer, bytes: View's own take 200.
const ICON_MAX: usize = 4096;

/// The most icons of one guest's answers kept for the process.
const ICONS_MAX: usize = 256;

/// The guests' icons, kept for the process (`Icon` holds a `&'static str`), each path once.
static ICONS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// View's icon of a guest's declaration, kept: a guest declares once.
fn icon(icon: wire::Icon) -> Icon {
    let mut kept = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
    match kept.get(icon.0.as_str()) {
        Some(path) => Icon(path),
        None => {
            let path = keep(icon.0);
            kept.insert(path);
            Icon(path)
        }
    }
}

impl Hosted {
    /// View's icon of a guest's answer, kept: a path of at most [`ICON_MAX`] bytes; the generic
    /// icon for a longer one, and for a new one past the guest's [`ICONS_MAX`], so a guest
    /// answering another path each time cannot fill the memory (principle 8).
    fn icon(&self, icon: wire::Icon) -> Icon {
        use std::sync::atomic::Ordering::Relaxed;
        let mut kept = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(path) = kept.get(icon.0.as_str()) {
            return Icon(path);
        }
        if icon.0.len() > ICON_MAX || self.icons.load(Relaxed) >= ICONS_MAX {
            return Icon::NONE;
        }
        self.icons.fetch_add(1, Relaxed);
        let path = keep(icon.0);
        kept.insert(path);
        Icon(path)
    }
}

/// View's Braille cell of the interface's.
fn braille_cell(cell: wire::BrailleCell) -> crate::BrailleCell {
    crate::BrailleCell {
        dots: cell.dots,
        under: cell.under,
        look: match cell.look {
            wire::CellLook::Letter => crate::CellLook::Letter,
            wire::CellLook::Sign => crate::CellLook::Sign,
            wire::CellLook::Unknown => crate::CellLook::Unknown,
            wire::CellLook::Unsure => crate::CellLook::Unsure,
        },
        framed: cell.framed,
    }
}

/// The interface's unit of View's.
pub(crate) fn unit(unit: Units) -> wire::Unit {
    match unit {
        Units::Millimeters => wire::Unit::Millimeters,
        Units::Inches => wire::Unit::Inches,
        Units::Points => wire::Unit::Points,
    }
}

/// The interface's page point of View's.
pub(crate) fn page_point(point: PagePoint) -> wire::PagePoint {
    wire::PagePoint {
        page: point.page,
        x: point.x,
        y: point.y,
    }
}

/// View's page point of the interface's.
pub(crate) fn view_point(point: wire::PagePoint) -> PagePoint {
    PagePoint {
        page: point.page,
        x: point.x,
        y: point.y,
    }
}

fn mods(mods: Mods) -> wire::Mods {
    wire::Mods {
        primary: mods.primary,
        shift: mods.shift,
        alt: mods.alt,
        control: mods.control,
    }
}

fn view_mods(mods: wire::Mods) -> Mods {
    Mods {
        primary: mods.primary,
        shift: mods.shift,
        alt: mods.alt,
        control: mods.control,
    }
}

fn chord(chord: wire::Chord) -> Result<Chord, String> {
    let key = Key::named(&chord.key).ok_or_else(|| format!("no key `{}`", chord.key))?;
    Ok(Chord::new(view_mods(chord.mods), key))
}

fn pointer(e: &PointerEvent) -> wire::PointerEvent {
    wire::PointerEvent {
        kind: match e.kind {
            PointerKind::Down => wire::PointerKind::Down,
            PointerKind::Move => wire::PointerKind::Move,
            PointerKind::Up => wire::PointerKind::Up,
            PointerKind::Leave => wire::PointerKind::Leave,
            PointerKind::Wheel { dx, dy, lines } => wire::PointerKind::Wheel { dx, dy, lines },
            PointerKind::Nudge { dx, dy, takes } => wire::PointerKind::Nudge { dx, dy, takes },
        },
        button: e.button.map(|button| match button {
            Button::Primary => wire::PointerButton::Primary,
            Button::Secondary => wire::PointerButton::Secondary,
            Button::Middle => wire::PointerButton::Middle,
        }),
        mods: mods(e.mods),
        surface: [e.surface.x, e.surface.y],
        page: e.page.map(page_point),
    }
}

fn key_event(e: &KeyEvent) -> wire::KeyEvent {
    wire::KeyEvent {
        key: format!("{:?}", e.key),
        mods: mods(e.mods),
        text: e.text.clone(),
    }
}

/// A text key of a guest as View's: `<id>` a message, `<id>.<attribute>` one of its attributes,
/// the attribute from `names`; one outside them refuses it (a Fluent id holds no dot).
fn key_of(names: &BTreeSet<&'static str>, key: String) -> Result<TextKey, String> {
    let Some((id, attribute)) = key.split_once('.') else {
        return Ok(TextKey::message(key));
    };
    match names.get(format!(".{attribute}").as_str()) {
        Some(name) => Ok(TextKey {
            attribute: Some(name.trim_start_matches('.')),
            ..TextKey::message(id)
        }),
        None => Err(format!("an attribute `{attribute}` its texts do not hold")),
    }
}

/// A text of a guest as View's, the argument and attribute names from `names`; one outside them
/// refuses it. Its arguments and plain texts are names out of a file too: no character that disturbs
/// the text shown stays in them ([`wire::disturbs`]), but a plain text keeps its lines.
fn text_of(names: &BTreeSet<&'static str>, text: wire::Text) -> Result<Text, String> {
    Ok(match text {
        wire::Text::Key(key) => Text::Key(key_of(names, key)?),
        wire::Text::Message { key, args } => Text::Message {
            key: key_of(names, key)?,
            args: (args.into_iter())
                .map(|(name, value)| match names.get(name.as_str()) {
                    Some(name) => Ok((*name, undisturbed(value))),
                    None => Err(format!("an argument `{name}` its texts do not hold")),
                })
                .collect::<Result<_, _>>()?,
        },
        wire::Text::Plain(text) => Text::Plain(undisturbed_lines(text)),
        wire::Text::Join(texts) => Text::Join(
            (texts.into_iter())
                .map(|text| text_of(names, text))
                .collect::<Result<_, _>>()?,
        ),
    })
}

/// A built-in guest's text as View's, its argument names from View's tables (tests of the crate).
#[cfg(test)]
pub(crate) fn built_in_text(text: wire::Text) -> Text {
    text_of(&view_names(), text).expect("the names of View's tables")
}

/// The interface's text of View's.
fn wire_text(text: Text) -> wire::Text {
    let key = |key: TextKey| match key.attribute {
        Some(attribute) => format!("{}.{attribute}", key.id),
        None => key.id,
    };
    match text {
        Text::Key(k) => wire::Text::Key(key(k)),
        Text::Message { key: k, args } => wire::Text::Message {
            key: key(k),
            args: (args.into_iter())
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        },
        Text::Plain(text) => wire::Text::Plain(text),
        Text::Join(texts) => wire::Text::Join(texts.into_iter().map(wire_text).collect()),
    }
}

/// A text as an argument of an error, whole: [`crate::Texts`] says it in the language asked for,
/// and a log has its keys and arguments.
pub(crate) fn kept_text(text: Text) -> String {
    // Strings alone: they always serialize.
    serde_json::to_string(&wire_text(text)).unwrap_or_default()
}

fn shape(shape: wire::PointerShape) -> PointerShape {
    match shape {
        wire::PointerShape::Arrow => PointerShape::Arrow,
        wire::PointerShape::Hand => PointerShape::Hand,
        wire::PointerShape::HandClosed => PointerShape::HandClosed,
        wire::PointerShape::Lens => PointerShape::Lens,
        wire::PointerShape::Eyedropper => PointerShape::Eyedropper,
        wire::PointerShape::EyedropperArea => PointerShape::EyedropperArea,
        wire::PointerShape::Cross => PointerShape::Cross,
        wire::PointerShape::Move => PointerShape::Move,
        wire::PointerShape::EdgeLevel => PointerShape::EdgeLevel,
        wire::PointerShape::EdgeUpright => PointerShape::EdgeUpright,
        wire::PointerShape::EdgeRising => PointerShape::EdgeRising,
        wire::PointerShape::EdgeFalling => PointerShape::EdgeFalling,
    }
}

fn tool_read(read: wire::Read) -> crate::extension::ToolRead {
    match read {
        wire::Read::Geometry => crate::extension::ToolRead::Geometry,
        wire::Read::Letters => crate::extension::ToolRead::Letters,
        wire::Read::Samples => crate::extension::ToolRead::Samples,
    }
}

fn aim(aim: wire::Aim) -> Aim {
    match aim {
        wire::Aim::Away => Aim::Away,
        wire::Aim::At { point, line } => Aim::At {
            point: view_point(point),
            line,
        },
    }
}

fn menu(menu: wire::Menu) -> MenuId {
    match menu {
        wire::Menu::Application => MenuId::Application,
        wire::Menu::File => MenuId::File,
        wire::Menu::Edit => MenuId::Edit,
        wire::Menu::View => MenuId::View,
        wire::Menu::Document => MenuId::Document,
        wire::Menu::Tools => MenuId::Tools,
        wire::Menu::Window => MenuId::Window,
        wire::Menu::Help => MenuId::Help,
    }
}

fn toolbar(place: wire::ToolbarPlace) -> ToolbarPlace {
    ToolbarPlace {
        group: place.group,
        order: place.order,
        apart: place.apart,
        yields: place.yields,
    }
}

/// Whether a request only reads the guest's state: one that may change it counts as a change of
/// what its finders' pop-ups show.
fn reads(request: &wire::Request) -> bool {
    use ifpdf_view_codes::barcodes::guest::{BARCODES_ASIDE, BARCODES_HELD};
    use wire::Request as R;
    // What Barcodes is asked at every drawing of the window, no command of its own.
    if let R::Run { command, .. } = request
        && (command == BARCODES_ASIDE || command.starts_with(BARCODES_HELD))
    {
        return true;
    }
    !matches!(
        request,
        R::Run { .. }
            | R::Pointer { .. }
            | R::Key { .. }
            | R::Opened { .. }
            | R::Page { .. }
            | R::Frame { .. }
            | R::Closed { .. }
            | R::Read { .. }
            | R::Found { .. }
            | R::Shown { .. }
            | R::SizeTaken { .. }
    )
}

/// What a window shows, for [`wire::Query::Shows`].
fn shows(session: &Session, window: u64) -> Option<wire::Shows> {
    let view = session.view(WindowId(window))?;
    let (turn, turn_back, scale, origin) = view.turned()?;
    Some(wire::Shows {
        page: view.page(),
        pages: view.pages,
        device: view.device(),
        stage: view.stage()?,
        turn,
        turn_back,
        scale,
        origin,
        pointer: view.pointer_at().map(|(at, m)| (at, mods(m))),
        area: [view.area().width, view.area().height],
        display: view.area().scale,
        ppi: view.window_ppi(),
        fit: view.scale_of(crate::view::Zoom::Fit),
        limit: crate::navigator::limit(view),
        percent: view.percent(),
        document: view.document?.0,
        tilt: view.askew().map(|askew| wire::Tilted {
            degrees: askew.tilt.degrees(),
            sides: askew.sides,
        }),
    })
}

/// Where a guest's content stands; by default where neither the core's pictures nor the buttons of a
/// place do.
#[derive(Clone, Copy, Default)]
struct Stands<'a> {
    /// The panel it is of, where the pictures stand; or View's own rows, which it stands among.
    panel: Option<Within<'a>>,
    /// In a panel or under a check's icon: whether a list of places brought its window nearer
    /// ([`Session::zoomed_in`]), what the zoom button of a [`wire::Content::Places`] does next.
    near: Option<bool>,
    /// The row of a long list it is in, which is of no panel otherwise.
    row: Option<LongRow<'a>>,
}

/// A row of a long list.
#[derive(Clone, Copy)]
struct LongRow<'a> {
    panel: &'a str,
    /// Whether it is as high as a row of two lines.
    tall: bool,
}

/// What a guest's content stands in, where that changes what may stand there.
#[derive(Clone, Copy)]
enum Within<'a> {
    Panel(&'a InPanel<'a>),
    /// Something in a panel that is no list: a row, a tree, a group. No field of several lines
    /// stands there.
    Part(&'a InPanel<'a>),
    /// The content of a group in a panel: as [`Within::Part`], and its items stand alone, each on a
    /// line of its own.
    Group(&'a InPanel<'a>),
    /// A tab of View's in the Settings window: a field takes no focus by itself there.
    ViewTab,
}

impl<'a> Stands<'a> {
    fn in_panel(&self) -> Option<&'a InPanel<'a>> {
        match self.panel {
            Some(Within::Panel(panel) | Within::Part(panel) | Within::Group(panel)) => Some(panel),
            Some(Within::ViewTab) | None => None,
        }
    }

    /// Where the content of one that is no list stands.
    fn deeper(self) -> Stands<'a> {
        let panel = match self.panel {
            Some(Within::Panel(panel) | Within::Group(panel)) => Some(Within::Part(panel)),
            other => other,
        };
        Stands { panel, ..self }
    }

    /// Where the content of a group stands.
    fn grouped(self) -> Stands<'a> {
        let panel = match self.panel {
            Some(Within::Panel(panel)) => Some(Within::Group(panel)),
            other => other,
        };
        Stands { panel, ..self }
    }

    /// Whether its panel has its main button already; none where one cannot stand.
    fn main(&self) -> Option<&'a std::cell::Cell<bool>> {
        match self.panel {
            Some(Within::Panel(panel) | Within::Group(panel)) => Some(&panel.main),
            Some(Within::Part(_) | Within::ViewTab) | None => None,
        }
    }
}

/// Why [`wire::kinds::Controls`] may not stand there.
const ALONE: &str = "controls side by side that are neither by themselves in a panel, nor in a group, nor \
                     in a row of a short list";

fn length_field(length: wire::LengthField) -> crate::LengthField {
    crate::LengthField {
        shown: units(length.shown),
        decimals: length.decimals,
        key: length.key,
    }
}

fn tree_item(tree: wire::TreeItem) -> crate::TreeItem {
    crate::TreeItem {
        level: tree.level,
        expanded: tree.expanded,
        parent: tree.parent,
    }
}

struct InPanel<'a> {
    id: &'a str,
    /// Whether the content is a drawer's.
    drawer: bool,
    /// Whether it stands in the place of the list of Structure.
    structure: bool,
    /// What fills [`wire::Content::Navigator`]; none with no page.
    navigator: &'a dyn Fn() -> Option<crate::Navigator>,
    /// The place of a canvas here, by its id; or why it has none.
    canvas: &'a dyn Fn(&str) -> Result<crate::CanvasKey, String>,
    /// The guest's own pictures and canvases met so far: an id names one.
    pictures: std::cell::RefCell<Vec<String>>,
    /// Whether its main button is met: one a panel.
    main: std::cell::Cell<bool>,
}

/// A command of View's a built-in guest runs by [`wire::Effect::Run`], with its settings read: the
/// command's own act, called as the command calls it.
enum Deed {
    Boxes(Option<bool>),
    Link(crate::session::linked::LinkSettings),
    Unlink,
}

impl Deed {
    fn run(self, session: &mut Session, window: WindowId) {
        match self {
            Deed::Boxes(shown) => crate::info::show_boxes(session, window, shown),
            // The other window may be gone, empty or waiting by now: nothing is done.
            Deed::Link(settings) => {
                session.link_by(window, settings);
            }
            Deed::Unlink => session.unlink(window),
        }
    }
}

/// The deed of a command a built-in guest asks to run: its id on the list, `view.boxes`, `view.link`
/// and `view.unlink` alone, and its settings as the command's schema takes them; why not otherwise.
fn runnable(command: &wire::Invocation) -> Result<Deed, &'static str> {
    const REFUSED: &str = "settings of a command its schema refuses";
    let settings = command.settings.clone();
    match command.id.as_str() {
        id if id == crate::info::BOXES.as_str() => crate::info::boxes_settings(settings)
            .map(Deed::Boxes)
            .map_err(|_| REFUSED),
        id if id == crate::viewing::LINK.as_str() => {
            crate::session::linked::link_settings(settings)
                .map(Deed::Link)
                .map_err(|_| REFUSED)
        }
        id if id == crate::viewing::UNLINK.as_str() => {
            crate::session::linked::no_settings(settings)
                .map(|()| Deed::Unlink)
                .map_err(|_| REFUSED)
        }
        _ => Err("a command off the list a guest may run"),
    }
}

fn failure(id: &str, reason: &str) -> wire::Failure {
    wire::Failure::new("extension.failed")
        .arg("id", id)
        .arg("reason", reason)
}

/// The reach of a tool's event, overlay or options: the session, read only.
struct Look<'s> {
    id: &'static str,
    session: &'s Session,
}

impl Reach for Look<'_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        look(self.id, self.session, query)
    }
}

/// The reach of a guest that gives its sizes ([`wire::Request::Sizes`]): its settings, the unit and
/// the language alone, since another guest waits for the answer.
struct Give<'s> {
    look: Look<'s>,
    /// It asked something else.
    strayed: bool,
}

impl Reach for Give<'_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        match query {
            wire::Query::Settings | wire::Query::Unit | wire::Query::Language => {
                self.look.ask(query)
            }
            _ => {
                self.strayed = true;
                Err(failure(
                    self.look.id,
                    "no such query while it gives its sizes",
                ))
            }
        }
    }
}

/// The reach of a command's run: the session, and saving the extension's settings.
struct Act<'s, 'c> {
    id: &'static str,
    cx: &'s mut RunContext<'c>,
}

impl Reach for Act<'_, '_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        let wire::Query::Save { settings } = query else {
            return look(self.id, self.cx.session(), query);
        };
        let size = serde_json::to_vec(&settings).map_or(usize::MAX, |bytes| bytes.len());
        if size > SETTINGS_MAX {
            return Err(failure(
                self.id,
                &format!("settings of {size} bytes, over {SETTINGS_MAX}"),
            ));
        }
        let id = self.id;
        (self.cx.session()).set_application(|a| {
            a.extension_settings
                .insert(id.to_string(), settings.clone());
        });
        Ok(wire::Answer::Done)
    }
}

/// A request's name for the logs, `guest.panel`: the word its variant's `Debug` begins with.
fn called(request: &wire::Request) -> String {
    /// Takes the first word and ends the writing.
    struct First(String);
    impl std::fmt::Write for First {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            for c in text.chars() {
                if !c.is_ascii_alphanumeric() {
                    return Err(std::fmt::Error);
                }
                self.0.push(c.to_ascii_lowercase());
            }
            Ok(())
        }
    }
    let mut first = First("guest.".to_string());
    let _ = std::fmt::Write::write_fmt(&mut first, format_args!("{request:?}"));
    first.0
}

/// What picks the Hand: a stopped guest's tool gives way to it.
fn hand() -> Reply {
    Reply::Run(Invocation {
        id: crate::TOOL_PICK.as_str().to_string(),
        settings: serde_json::json!({ "id": crate::viewing::HAND }),
    })
}

/// Which of its declared reads a guest's tool wants now, asked by [`wire::Request::Reads`] where
/// View keeps a tool's reads ready: a read outside the tool's declaration stops the guest; a
/// failed call keeps the declared reads, as they were kept before the request.
struct GuestReads {
    hosted: Arc<Hosted>,
    declared: Vec<wire::Read>,
}

impl crate::extension::ReadsWhen for GuestReads {
    fn wants(&self, session: &Session, window: WindowId, read: crate::extension::ToolRead) -> bool {
        if self.hosted.stopped().is_some() {
            return false;
        }
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        let request = wire::Request::Reads { window: window.0 };
        match self.hosted.call(&mut reach, request) {
            Ok(wire::Response::Reads(reads)) => {
                if reads.iter().all(|wanted| self.declared.contains(wanted)) {
                    reads.into_iter().any(|wanted| tool_read(wanted) == read)
                } else {
                    self.hosted
                        .stop("a read its tool did not declare".to_string());
                    false
                }
            }
            Ok(_) => {
                self.hosted
                    .stop("an answer out of place to `reads`".to_string());
                false
            }
            Err(error) => {
                tracing::warn!(extension = self.hosted.id, %error, "extension's reads failed");
                self.hosted.stopped().is_none()
            }
        }
    }
}

/// A guest's tool in one window.
struct GuestTool {
    hosted: Arc<Hosted>,
    spec: ToolSpec,
    aim: bool,
    /// It answers what it claims; one that does not is read by its shape.
    claims: bool,
    twice: Option<Invocation>,
    /// The drag of its finder's frames, when its declaration names one: View's frame tool.
    drag: Option<FrameDrag>,
}

impl GuestTool {
    /// One call of a request that names the window and the tool; `None` on a failure.
    fn ask(
        &self,
        session: &Session,
        window: WindowId,
        request: impl FnOnce(u64, String) -> wire::Request,
    ) -> Option<wire::Response> {
        let mut reach = Look {
            id: self.hosted.id,
            session,
        };
        let request = request(window.0, self.spec.id.to_string());
        match self.hosted.call(&mut reach, request) {
            Ok(response) => Some(response),
            Err(error) => {
                tracing::warn!(tool = self.spec.id, %error, "extension's tool failed");
                None
            }
        }
    }

    /// A tool's reply as View's; anything else stops the guest.
    fn reply(&self, response: Option<wire::Response>) -> Reply {
        let reply = match response {
            Some(wire::Response::Reply(reply)) => self.hosted.reply(reply),
            Some(_) => Err("an answer out of place to an event".to_string()),
            None => Ok(Reply::Ignored),
        };
        match reply {
            _ if self.hosted.stopped().is_some() => hand(),
            Ok(reply) => reply,
            Err(reason) => {
                self.hosted.stop(reason);
                hand()
            }
        }
    }
}

impl Tool for GuestTool {
    fn spec(&self) -> ToolSpec {
        self.spec
    }

    fn pointer(&mut self, cx: &mut ToolContext<'_>, e: &PointerEvent) -> Reply {
        if self.hosted.stopped().is_some() {
            return hand();
        }
        if let Some(drag) = &mut self.drag {
            return drag.pointer(cx, e);
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Pointer {
                window,
                tool,
                event: pointer(e),
            }
        });
        match self.reply(response) {
            Reply::Ignored if matches!(e.kind, PointerKind::Wheel { .. }) => {
                crate::viewing::wheel(cx, e)
            }
            reply => reply,
        }
    }

    fn key(&mut self, cx: &mut ToolContext<'_>, e: &KeyEvent) -> Reply {
        if self.hosted.stopped().is_some() {
            return hand();
        }
        if let Some(drag) = &mut self.drag {
            return drag.key(cx, e);
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Key {
                window,
                tool,
                event: key_event(e),
            }
        });
        self.reply(response)
    }

    fn shape(&self, cx: &ToolView<'_>) -> PointerShape {
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Shape { window, tool }
        });
        match response {
            Some(wire::Response::Shape(s)) => shape(s),
            Some(_) => {
                self.hosted
                    .stop("an answer out of place to `shape`".to_string());
                PointerShape::Arrow
            }
            None => self.spec.shape,
        }
    }

    /// A frame tool's are its frame's, what its finder read; another tool's, its own.
    fn tags(&self, cx: &ToolView<'_>) -> Option<Arc<[crate::extension::Tag]>> {
        if let Some(drag) = &self.drag {
            return drag.tags(cx);
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Tags { window, tool }
        });
        match self.hosted.tags(response?) {
            Ok(tags) => (!tags.is_empty()).then(|| tags.into()),
            Err(reason) => {
                self.hosted.stop(reason);
                None
            }
        }
    }

    fn popup(&self, cx: &ToolView<'_>) -> Option<crate::extension::Popup> {
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Popup { window, tool }
        });
        let popup = match response? {
            wire::Response::Popup(popup) => popup.map(|p| self.hosted.popup(p)),
            _ => Some(Err("an answer out of place to `popup`".to_string())),
        };
        match popup? {
            Ok(mut popup) => {
                // The interface's cells have no color: View's own dim the column Original.
                if self.hosted.id == crate::session::meter::METER
                    && cx.session().has_original(cx.window())
                {
                    first_is_original(&mut popup.rows);
                }
                Some(popup)
            }
            Err(reason) => {
                self.hosted.stop(reason);
                None
            }
        }
    }

    fn menu(&self, cx: &ToolView<'_>) -> Option<crate::extension::ThingMenu> {
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Menu { window, tool }
        });
        let menu = match response? {
            wire::Response::Menu(menu) => self.hosted.thing_menu(menu?),
            _ => Err("an answer out of place to `menu`".to_string()),
        };
        menu.unwrap_or_else(|reason| {
            self.hosted.stop(reason);
            None
        })
    }

    /// A frame tool's is its frame's, its finder's marks among them; another tool's, its own.
    fn overlay(&self, cx: &ToolView<'_>, out: &mut Overlay) {
        if let Some(drag) = &self.drag {
            return drag.overlay(cx, out);
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Overlay { window, tool }
        });
        let marks = match response {
            Some(wire::Response::Marks(marks)) => (marks.into_iter())
                .map(|mark| self.hosted.mark(mark))
                .collect::<Result<Vec<_>, _>>(),
            Some(_) => Err("an answer out of place to `overlay`".to_string()),
            None => Ok(Vec::new()),
        };
        match marks {
            Ok(marks) => marks.into_iter().for_each(|mark| out.push(mark)),
            Err(reason) => self.hosted.stop(reason),
        }
    }

    fn options(&self, cx: &ToolView<'_>) -> Option<Content> {
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Options { window, tool }
        });
        let content = match response {
            Some(wire::Response::Content(content)) => content.map(|c| self.hosted.content(c)),
            Some(_) => Some(Err("an answer out of place to `options`".to_string())),
            None => None,
        };
        match content? {
            Ok(content) => Some(content),
            Err(reason) => {
                self.hosted.stop(reason);
                None
            }
        }
    }

    fn twice(&self) -> Option<Invocation> {
        self.twice.clone()
    }

    fn claims(&self, cx: &ToolView<'_>) -> bool {
        if !self.claims {
            return self.shape(cx).takes_hold();
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Claims { window, tool }
        });
        match response {
            Some(wire::Response::Claims(claims)) => claims,
            Some(_) => {
                self.hosted
                    .stop("an answer out of place to `claims`".to_string());
                false
            }
            None => false,
        }
    }

    fn aim(&self, cx: &ToolView<'_>) -> Aim {
        if !self.aim {
            return Aim::Never;
        }
        let response = self.ask(cx.session(), cx.window(), |window, tool| {
            wire::Request::Aim { window, tool }
        });
        match response {
            Some(wire::Response::Aim(a)) => match fits::aim(&a) {
                Ok(()) => aim(a),
                Err(reason) => {
                    self.hosted.stop(reason);
                    Aim::Away
                }
            },
            Some(_) => {
                self.hosted
                    .stop("an answer out of place to `aim`".to_string());
                Aim::Away
            }
            None => Aim::Away,
        }
    }
}

/// The longest address browsed, bytes.
const ADDRESS_MAX: usize = 2048;

/// Who asks for an address to be browsed ([`browsable`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Browses {
    /// A guest, by an effect of its command.
    Guest,
    /// A command or an attendant, in Rust.
    Program,
}

/// Whether View hands `address` to the system for who asks:
/// `https://`, for [`Browses::Program`] a letter's `mailto:` too, and in a debug build a server of a
/// test at `http://localhost:<port>`; of printable ASCII, at most [`ADDRESS_MAX`] bytes.
pub(crate) fn browsable(address: &str, by: Browses) -> bool {
    let after = |scheme| (address.strip_prefix(scheme)).is_some_and(|rest: &str| !rest.is_empty());
    let local = || {
        let port = address
            .strip_prefix("http://localhost:")
            .unwrap_or_default();
        let digits = port.bytes().take_while(u8::is_ascii_digit).count();
        let ends = (port.as_bytes().get(digits)).is_none_or(|next| *next == b'/');
        cfg!(debug_assertions) && (1..=5).contains(&digits) && ends
    };
    address.len() <= ADDRESS_MAX
        && address.bytes().all(|b| b.is_ascii_graphic())
        && (after("https://") || (by == Browses::Program && (after("mailto:") || local())))
}

/// A string of a declaration, kept for the session: the registrar holds `&'static str`.
fn keep(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// The argument names a Fluent table holds, each `$name`, and its attributes, each as `.name`.
fn names_of(ftl: &'static str, names: &mut BTreeSet<&'static str>) {
    for line in ftl.lines() {
        let attribute = line.trim_start();
        if line.len() > attribute.len()
            && attribute.starts_with('.')
            && let Some((name, _)) = attribute.split_once('=')
        {
            names.insert(name.trim_end());
        }
    }
    let mut rest = ftl;
    while let Some(at) = rest.find('$') {
        let after = rest.split_at(at).1.trim_start_matches('$');
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(after.len());
        let (name, tail) = after.split_at(end);
        if !name.is_empty() {
            names.insert(name);
        }
        rest = tail;
    }
}

/// The error codes a guest may fail with: View's for a native one, and its own, each a failure's
/// key as the guest spells it whose message `error-<code, '.' as '-'>` its tables hold.
///
#[derive(Default)]
struct ErrorCodes {
    /// View's codes are its too: a native guest's.
    native: bool,
    /// What its own codes begin with: an outside guest's `<id>.`, a native one's nothing.
    prefix: String,
    /// The `error-…` messages of its tables.
    texts: BTreeSet<String>,
    /// By the text's name, the spelling its code was first told in, kept for good.
    told: Mutex<BTreeMap<String, &'static str>>,
}

impl ErrorCodes {
    /// Takes the `error-…` messages of one of its tables.
    fn read(&mut self, ftl: &str) {
        let texts = message_ids(ftl).filter(|id| id.starts_with("error-"));
        self.texts.extend(texts.map(str::to_string));
    }

    /// Whether its own tables hold the message of `key`.
    fn own(&self, key: &str) -> bool {
        key.starts_with(&self.prefix) && self.texts.contains(&TextKey::error(key).id)
    }

    /// The code a failure's key is, if it is one of the guest's. A text takes one spelling of its
    /// code: at most as many strings are kept as there are texts.
    fn get(&self, key: &str) -> Option<&'static str> {
        if self.native
            && let Some(code) = ERROR_CODES.iter().find(|code| **code == key)
        {
            return Some(code);
        }
        if !self.own(key) {
            return None;
        }
        let name = TextKey::error(key).id;
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let code = *told.entry(name).or_insert_with(|| keep(key.to_string()));
        (code == key).then_some(code)
    }
}

/// The ids of a Fluent table's messages and terms, as the text tables' parser reads them.
fn entry_ids(ftl: &str) -> Vec<&str> {
    use fluent_syntax::ast::Entry;
    let resource =
        fluent_syntax::parser::parse_runtime(ftl).unwrap_or_else(|(resource, _)| resource);
    (resource.body.into_iter())
        .filter_map(|entry| match entry {
            Entry::Message(message) => Some(message.id.name),
            Entry::Term(term) => Some(term.id.name),
            _ => None,
        })
        .collect()
}

/// The messages View reads by the ids of what a guest declares: the title of each of its commands,
/// those View registers for a finder and for a mode among them, and of each tool, quality control tool and panel.
/// What else it declares brings its own words: a format its name, a switch the texts of its
/// answers, the extension the keys of its name and its line.
fn titles_of(declaration: &wire::Declaration) -> BTreeSet<String> {
    let of_finders = (declaration.finders.iter())
        .flat_map(|finder| ["frame", "clear"].map(|command| format!("{}.{command}", finder.id)));
    let commands = (declaration
        .commands
        .iter()
        .map(|command| command.id.clone()))
    .chain(of_finders)
    .chain(declaration.modes.iter().map(|mode| mode.id.clone()))
    .map(|id| format!("command-{}", id.replace('.', "-")));
    let tools = (declaration.tools.iter()).map(|tool| TextKey::tool_title(&tool.id).id);
    let checks = (declaration.checks.iter()).map(|check| TextKey::check_title(&check.id).id);
    let panels = (declaration.panels.iter()).map(|panel| TextKey::panel_title(&panel.id).id);
    commands.chain(tools).chain(checks).chain(panels).collect()
}

/// A message or term of an outside guest's table is its own: under its prefix `own` (its id,
/// '.' as '-') and a dash, the error of a code under it (`error-<own>-`), or one of the `titles`
/// View reads by the ids it declares ([`titles_of`]). So it never names a text of View's.
fn owns(own: &str, titles: &BTreeSet<String>, entry: &str) -> bool {
    let under = ["", "error-"].iter().any(|lead| {
        (entry.strip_prefix(lead))
            .and_then(|rest| rest.strip_prefix(own))
            .is_some_and(|rest| rest.starts_with('-'))
    });
    under || titles.contains(entry)
}

/// The message ids of a Fluent table, read as [`crate::texts::Texts`] reads them to refuse one
/// already present: each line `<id> =` whose id is a letter then letters, digits, `-` and `_`.
fn message_ids(ftl: &str) -> impl Iterator<Item = &str> {
    ftl.lines().filter_map(|line| {
        let name = line.split_once('=')?.0.trim_end();
        let mut bytes = name.bytes();
        let first = bytes.next()?;
        let ok = first.is_ascii_alphabetic()
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then_some(name)
    })
}

/// An extension's id: words of lowercase ASCII letters and digits joined by dots.
pub(crate) fn extension_id(id: &str) -> bool {
    id.split('.').all(|word| {
        !word.is_empty() && (word.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// The extension a guest registers as.
struct Proxies {
    name: &'static str,
    declaration: wire::Declaration,
    texts: Vec<(Language, &'static str)>,
    hosted: Arc<Hosted>,
    make: Option<GuestMaker>,
    /// What it registers beside its guest, under its id, so its switch off refuses that too:
    /// View's own of a built-in extension,
    /// a module's own part. Taken by its one registration.
    own: std::cell::Cell<Option<OwnPart>>,
}

/// What an extension registers beside its guest, under the guest's id: commands, tools, color picks,
/// the gates of the tools the guest declares ([`Registrar::gate`]) and one attendant,
/// and the
/// parts of the canvases in the guest's panels ([`Registrar::canvas`]) and over the page
/// ([`Registrar::page_canvas`]). It shares its state with the guest by an `Arc` of its own.
pub type OwnPart = Box<dyn FnOnce(&mut Registrar) -> Result<(), Error>>;

/// The switches a guest declares, as View asks them ([`switch::GuestSwitch`]).
fn switches_of(
    hosted: &Arc<Hosted>,
    declaration: &wire::Declaration,
) -> Vec<Arc<dyn crate::extension::Switch>> {
    (declaration.switches.iter())
        .map(|decl| {
            Arc::new(switch::GuestSwitch {
                hosted: Arc::clone(hosted),
                id: keep(decl.id.clone()),
                group: match decl.group {
                    wire::CheckGroup::Find => CheckGroup::Find,
                    wire::CheckGroup::Simulate => CheckGroup::Simulate,
                },
                icon: icon(decl.icon.clone()),
            }) as Arc<dyn crate::extension::Switch>
        })
        .collect()
}

/// The switches of a built-in guest as its registration gives them, under its id, for a session
/// made without the registrar (`session::own_switches`, as the core's own fields of the
/// composite): the guest holds nothing, so one serves every such session.
pub(crate) fn built_in_switches(guest: Box<dyn Guest>) -> Vec<crate::extension::SwitchEntry> {
    let (hosted, declaration) = built_in_hosted(guest);
    (switches_of(&hosted, &declaration).into_iter())
        .map(|switch| crate::extension::SwitchEntry {
            source: hosted.id,
            switch,
        })
        .collect()
}

/// The fields of the composite a built-in guest owns (`Repeat`, `Outlines`) and its modes of the
/// window as its registration gives them, under its id, for a session made without the registrar
/// (`session::own_fields`), as [`built_in_switches`].
pub(crate) fn built_in_fields(
    guest: Box<dyn Guest>,
) -> (
    Vec<crate::extension::FieldEntry>,
    Vec<crate::extension::ModeEntry>,
) {
    let (hosted, declaration) = built_in_hosted(guest);
    let modes = (declaration.modes.iter())
        .map(|decl| crate::extension::ModeEntry {
            id: keep(decl.id.clone()),
            source: hosted.id,
            owner: Arc::new(GuestMode(Arc::clone(&hosted))),
        })
        .collect();
    let fields = (declaration.treats.iter())
        .filter_map(|&field| {
            Some(crate::extension::FieldEntry {
                source: hosted.id,
                field: own_field(field)?,
                owner: Arc::new(GuestField {
                    hosted: Arc::clone(&hosted),
                    field,
                }),
            })
        })
        .collect();
    (fields, modes)
}

/// The formats a guest declares, `make` making the instances of each file.
fn formats_of<'d>(
    hosted: &'d Arc<Hosted>,
    declaration: &'d wire::Declaration,
    make: &'d GuestMaker,
) -> impl Iterator<Item = Format> + 'd {
    declaration.formats.iter().map(|decl| Format {
        hosted: Arc::clone(hosted),
        decl: decl.clone(),
        make: Arc::clone(make),
        late: Arc::default(),
    })
}

/// A built-in guest hosted as its registration hosts it, and its declaration.
fn built_in_hosted(guest: Box<dyn Guest>) -> (Arc<Hosted>, wire::Declaration) {
    let declaration = guest.declare();
    let names = Arc::new(RwLock::new(view_names()));
    let codes = ErrorCodes {
        native: true,
        ..Default::default()
    };
    let id = keep(declaration.about.id.clone());
    let hosted = Arc::new(Hosted {
        id,
        origin: Origin::BuiltIn,
        about: declaration.about.clone(),
        guest: Mutex::new(guest),
        stopped: Stop::default(),
        own_part: false,
        modes: !declaration.modes.is_empty(),
        tools: Vec::new(),
        checks: Vec::new(),
        finders: Vec::new(),
        names,
        hints: Hints::default(),
        codes,
        searched: Mutex::default(),
        read: Mutex::default(),
        marks: false,
        sizes: false,
        comment_buttons: false,
        opacity: false,
        commands: Vec::new(),
        tabs: Vec::new(),
        changes: Default::default(),
        icons: Default::default(),
        before: None,
        off: Mutex::default(),
        is_off: Default::default(),
        component: [0; 32],
    });
    (hosted, declaration)
}

impl Proxies {
    fn refused(&self, reason: String) -> Error {
        Error::new("extension.failed")
            .arg("id", self.name)
            .arg("reason", reason)
    }

    /// Runs a module's own part and holds it to its rules:
    /// it adds commands, tools, color picks and one attendant alone; the title of each
    /// command and tool is in the guest's own tables, in English at least, or in View's for an
    /// extension in the place of one left out ([`crate::ViewWithout`]); each window of a panel has
    /// its command. `extension.failed` else, and for a panic of it. What it adds is called within
    /// the border of the extension ([`border`]).
    fn own_part(&self, r: &mut Registrar, own: OwnPart) -> Result<(), Error> {
        let others = r.beside_own_parts();
        let commands = r.registry().specs().count();
        let tools: BTreeSet<_> = r.tools().map(|(_, tool)| tool.id).collect();
        let around = r.bordered(Some(self.hosted.border()));
        let ran = catch_unwind(AssertUnwindSafe(|| own(r)));
        r.bordered(around);
        ran.unwrap_or_else(|payload| {
            Err(self.refused(crate::jobs::panic_message(payload.as_ref())))
        })?;
        let more = (others.iter().zip(r.beside_own_parts())).find(|(was, now)| was.1 != now.1);
        if let Some(((what, _), _)) = more {
            return Err(self.refused(format!("its own part registers {what}")));
        }
        let mut words = crate::Texts::new();
        for (language, ftl) in &self.texts {
            words.add(self.name, language, ftl)?;
        }
        let in_place = r.left_out().contains(&self.name);
        let titled = |key: &TextKey| {
            words.has(&Language::ENGLISH, key)
                || (in_place && message_ids(ENGLISH_TEXTS).any(|id| id == key.id))
        };
        let titles = (r.registry().specs().skip(commands))
            .map(|spec| TextKey::command_title(spec.id))
            .chain(
                (r.tools().map(|(_, tool)| tool.id))
                    .filter(|id| !tools.contains(id))
                    .map(TextKey::tool_title),
            );
        if let Some(title) = titles.into_iter().find(|title| !titled(title)) {
            let reason = format!("no message `{}` in its English table", title.id);
            return Err(self.refused(reason));
        }
        let windows = (self.declaration.panels.iter()).filter_map(|panel| panel.window.as_ref());
        for window in windows {
            if r.registry().source(&window.command) != Some(self.name) {
                return Err(self.refused(no_window(window)));
            }
        }
        Ok(())
    }

    /// Refuses a word the person would read as a key: of a switch of the toolbar, of a panel's tab.
    fn words_told(&self) -> Result<(), Error> {
        let mut words = crate::Texts::new();
        for (language, ftl) in &self.texts {
            words.add(self.name, language, ftl)?;
        }
        self.toolbar_switches(&words)?;
        for panel in &self.declaration.panels {
            let (wire::PanelPlace::Source(face)
            | wire::PanelPlace::Detail(face)
            | wire::PanelPlace::Work(face)) = &panel.place
            else {
                continue;
            };
            if let Some(word) = &face.word
                && !words.has(&Language::ENGLISH, &TextKey::message(word))
            {
                let reason = format!(
                    "no message `{word}` in its English table, the word of its panel `{}`",
                    panel.id
                );
                return Err(self.refused(reason));
            }
        }
        Ok(())
    }

    /// Refuses a switch of the toolbar that would come apart there or turn itself off at a second
    /// press.
    fn toolbar_switches(&self, words: &crate::Texts) -> Result<(), Error> {
        let mut before: Vec<(&wire::SwitchPlace, wire::ToolbarPlace)> = Vec::new();
        for command in &self.declaration.commands {
            let Some(button) = &command.toolbar else {
                continue;
            };
            let Some(at) = &button.switch else {
                continue;
            };
            let (id, name) = (&command.id, &at.name);
            let fellows = || before.iter().filter(|(of, _)| of.name == *name);
            let reason = if fellows().any(|(_, place)| *place != button.place) {
                format!("the button of `{id}` is at another place than its switch `{name}`")
            } else if fellows().any(|(of, _)| of.rank == at.rank) {
                format!("the button of `{id}` has a rank taken in its switch `{name}`")
            } else if !self.declaration.checked.contains(id) {
                format!("`{id}` is a switch's button and not in `checked`")
            } else if !crate::registry::settings_keys(&command.settings).contains("on") {
                format!("`{id}` is a switch's button and takes no setting `on`")
            } else if !words.has(&Language::ENGLISH, &TextKey::message(name)) {
                format!("no message `{name}` in its English table")
            } else {
                before.push((at, button.place));
                continue;
            };
            return Err(self.refused(reason));
        }
        Ok(())
    }

    fn command(&self, r: &mut Registrar, decl: &wire::CommandDecl) -> Result<(), Error> {
        let id = keep(decl.id.clone());
        let mut spec = Spec::new(CommandId::new(id));
        if decl.mcp {
            spec = spec.mcp();
        }
        if let Some(place) = decl.menu {
            spec = spec.menu(MenuPlace::new(menu(place.menu), place.group, place.order));
        }
        if let Some(c) = &decl.chord {
            spec = spec.chord(chord(c.clone()).map_err(|reason| self.refused(reason))?);
        }
        if let Some(button) = &decl.toolbar {
            spec = spec.toolbar(toolbar(button.place), Icon(keep(button.icon.0.clone())));
            spec.words = button.words;
            if let Some(at) = &button.switch {
                let of = crate::registry::SwitchOf {
                    owner: self.name,
                    name: keep(at.name.clone()),
                };
                spec = spec.one_of(of, at.rank);
            }
        }
        spec = spec.refused_waiting(decl.refused_waiting);
        if let Some(title) = &decl.title {
            r.title_command(spec.id, title);
        }
        let hosted = Arc::clone(&self.hosted);
        let run: Runner = Box::new(move |cx, settings| {
            let ran = crate::Invocation {
                id: id.to_string(),
                settings,
            };
            let request = wire::Request::Run {
                window: cx.window().map(|w| w.0),
                command: ran.id.clone(),
                settings: ran.settings.clone(),
            };
            let window = cx.window();
            let mut reach = Act { id: hosted.id, cx };
            let result = match hosted.call(&mut reach, request) {
                Ok(wire::Response::Output(output)) if output.is_object() => Ok(output),
                Ok(wire::Response::Ran { output, effects }) if output.is_object() => {
                    hosted.effects(cx, window, &ran, effects).map(|()| output)
                }
                Ok(_) => Err(hosted.wrong(id)),
                Err(error) => Err(error),
            };
            (hosted.searched.lock())
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            (hosted.read.lock())
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            // Its finders: their page readings by the core's reader are planned again after it.
            if let Some(window) = window {
                for finder in &hosted.finders {
                    let stop = id.strip_suffix(".stop") == Some(finder.0);
                    finder::replan(&hosted, cx.session(), window, *finder, stop);
                }
            }
            // Done, it ends its window's message of an earlier refusal of the commands of its
            // first word, as View's tools do (`quality::done`).
            if result.is_ok() {
                let word = id.split('.').next().unwrap_or(id);
                crate::session::quality::done(cx, &format!("{word}."));
            }
            // What it changed of its treatment is taken in every window at once, as View's
            // marking tools take theirs (`Session::set_marks`): its lock is free again.
            let session = cx.session();
            for each in session.windows().to_vec() {
                session.sync_over(each);
            }
            if hosted.stopped().is_some()
                && let Some(window) = window
            {
                let held = cx.session().tool(window);
                if held.is_some_and(|held| hosted.tools.iter().any(|tool| tool == held)) {
                    let _ = cx.session().pick_tool(window, crate::viewing::HAND);
                }
            }
            result
        });
        let checked: Checker = if self.declaration.checked.contains(&decl.id) {
            let hosted = Arc::clone(&self.hosted);
            Box::new(move |session, window| hosted.checked(session, window, id))
        } else {
            Box::new(|_, _| None)
        };
        r.command_entry(
            spec,
            decl.settings.clone(),
            decl.output.clone(),
            run,
            checked,
        )?;
        r.pick(id, panel::pick(&self.hosted, id))
    }

    fn tool(&self, r: &mut Registrar, decl: &wire::ToolDecl) -> Result<(), Error> {
        let spec = ToolSpec {
            id: keep(decl.id.clone()),
            chord: match &decl.chord {
                Some(c) => Some(chord(c.clone()).map_err(|reason| self.refused(reason))?),
                None => None,
            },
            icon: Icon(keep(decl.icon.0.clone())),
            toolbar: decl.toolbar.map(toolbar),
            shape: shape(decl.shape),
        };
        let twice = (decl.twice.clone())
            .map(|run| self.hosted.invocation(run))
            .transpose()?;
        let (hosted, aim, claims) = (Arc::clone(&self.hosted), decl.aim, decl.claims);
        let finder = (decl.frame.as_ref())
            .filter(|id| self.declaration.finders.iter().any(|f| &f.id == *id))
            .map(|id| Finder(keep(id.clone())));
        let reads: Vec<_> = (decl.reads.iter()).map(|read| tool_read(*read)).collect();
        let when = (!reads.is_empty()).then(|| {
            Arc::new(GuestReads {
                hosted: Arc::clone(&self.hosted),
                declared: decl.reads.clone(),
            }) as Arc<dyn crate::extension::ReadsWhen>
        });
        r.reads(spec.id, &reads, when);
        r.declared_tool(Box::new(move || {
            Box::new(GuestTool {
                hosted: Arc::clone(&hosted),
                spec,
                aim,
                claims,
                twice: twice.clone(),
                drag: finder.map(FrameDrag::new),
            })
        }))
    }

    /// A finder: its frame's two commands, then the finder.
    fn finder(&self, r: &mut Registrar, decl: &wire::FinderDecl) -> Result<(), Error> {
        let finder = Finder(keep(decl.id.clone()));
        let frame = CommandId::new(keep(format!("{}.frame", decl.id)));
        let clear = CommandId::new(keep(format!("{}.clear", decl.id)));
        let hosted = Arc::clone(&self.hosted);
        let hold: Runner = Box::new(move |cx, settings| {
            let rect: FrameRect = serde_json::from_value(settings).map_err(|error| {
                Error::new("command.settings")
                    .arg("id", frame.as_str())
                    .arg("reason", error.to_string())
            })?;
            if let Some(window) = cx.window() {
                let rect = crate::PageRect {
                    page: rect.page,
                    left: rect.left.min(rect.right),
                    bottom: rect.bottom.min(rect.top),
                    right: rect.left.max(rect.right),
                    top: rect.bottom.max(rect.top),
                };
                cx.session().hold_frame(window, finder, rect)?;
                // Another frame, its pieces read anew, the same as before or not.
                (hosted.read.lock())
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|(shown, _), _| *shown != window.0);
            }
            Ok(serde_json::json!({}))
        });
        let let_go: Runner = Box::new(|cx, _| {
            if let Some(window) = cx.window() {
                cx.session().clear_frame(window);
            }
            Ok(serde_json::json!({}))
        });
        let number = serde_json::json!({ "type": "number" });
        let rect = serde_json::json!({
            "type": "object",
            "properties": {
                "page": { "type": "integer", "minimum": 1 },
                "left": number, "bottom": number, "right": number, "top": number,
            },
            "required": ["page", "left", "bottom", "right", "top"],
            "additionalProperties": false,
        });
        let empty = serde_json::json!({ "type": "object", "additionalProperties": false });
        let output = serde_json::json!({ "type": "object" });
        let none: fn() -> Checker = || Box::new(|_, _| None);
        let mut spec = match decl.mcp {
            true => Spec::new(frame).mcp(),
            false => Spec::new(frame),
        };
        spec = spec.refused_waiting(decl.refused_waiting);
        r.command_entry(spec, rect, output.clone(), hold, none())?;
        r.command_entry(Spec::new(clear), empty, output, let_go, none())?;
        r.finder(
            finder,
            Arc::new(GuestFinder {
                hosted: Arc::clone(&self.hosted),
                finder,
                frame,
                clear,
                make: self.make.clone(),
                tool: (self.declaration.tools.iter())
                    .find(|tool| tool.frame.as_ref() == Some(&decl.id))
                    .map(|tool| keep(tool.id.clone())),
                inks: decl.inks,
                framed: Mutex::default(),
            }),
            self.hosted.origin.native(),
        )
    }
}

/// The settings of a guest finder's frame command, as those of `meter.area`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameRect {
    page: usize,
    left: f64,
    bottom: f64,
    right: f64,
    top: f64,
}

impl Extension for Proxies {
    fn name(&self) -> &'static str {
        self.name
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        for (language, ftl) in &self.texts {
            r.texts(language.clone(), ftl)?;
        }
        r.stand_by(&self.declaration.places);
        if self.hosted.origin != Origin::BuiltIn {
            r.name_extension(TextKey::message(&self.hosted.about().name));
        }
        self.words_told()?;
        for command in &self.declaration.commands {
            self.command(r, command)?;
        }
        for decl in &self.declaration.modes {
            let c = (decl.chord.clone().map(chord).transpose())
                .map_err(|reason| self.refused(reason))?;
            let owner = Arc::new(GuestMode(Arc::clone(&self.hosted)));
            r.mode(keep(decl.id.clone()), c, icon(decl.icon.clone()), owner)?;
        }
        for finder in &self.declaration.finders {
            self.finder(r, finder)?;
        }
        for tool in &self.declaration.tools {
            self.tool(r, tool)?;
        }
        let of_check = (self.declaration.treats.iter().copied())
            .filter(|field| own_field(*field).is_none())
            .collect::<Vec<_>>();
        for decl in &self.declaration.checks {
            r.check(Arc::new(GuestCheck {
                hosted: Arc::clone(&self.hosted),
                spec: CheckSpec {
                    id: keep(decl.id.clone()),
                    group: match decl.group {
                        wire::CheckGroup::Find => CheckGroup::Find,
                        wire::CheckGroup::Simulate => CheckGroup::Simulate,
                    },
                    icon: icon(decl.icon.clone()),
                },
                tool: decl.tool.clone().map(keep),
                treats: of_check.clone(),
            }))?;
        }
        for decl in &self.declaration.panels {
            let panel = GuestPanel::new(Arc::clone(&self.hosted), decl);
            r.panel(Box::new(panel.map_err(|reason| self.refused(reason))?))?;
        }
        for &field in &self.declaration.treats {
            if let Some(own) = own_field(field) {
                let hosted = Arc::clone(&self.hosted);
                r.treats(own, Arc::new(GuestField { hosted, field }))?;
            }
        }
        for switch in switches_of(&self.hosted, &self.declaration) {
            r.switch(switch)?;
        }
        for decl in &self.declaration.arrangements {
            r.arrangement(keep(decl.id.clone()), decl.hidden.clone())?;
        }
        if let Some(make) = &self.make {
            for format in formats_of(&self.hosted, &self.declaration, make) {
                r.format(keep(format.decl().id.clone()), format)?;
            }
        }
        match self.own.take() {
            Some(own) if self.hosted.origin == Origin::Module => self.own_part(r, own),
            Some(own) => r.built_in_part(self.hosted.border(), own),
            None => Ok(()),
        }
    }
}

/// Why a panel's own window is refused: its command is none of its extension's.
fn no_window(window: &wire::OwnWindow) -> String {
    format!("a window opened by `{}`", window.command)
}

impl Registrar {
    /// Registers a guest, native or outside, as proxies of its commands and tools; keeps
    /// every refusal of the registrar. An outside guest's id may not begin with a word of an id
    /// registered before it, nor one of [`VIEW_PREFIXES`], and every id it declares begins with
    /// its own and a dot: it can never shadow View (`extension.outside`). Its text tables are in
    /// languages View ships, and each of their messages and terms is its own ([`owns`]), else
    /// `extension.outside`; a tool's `twice` passes [`Hosted::invocation`]. A panic of `declare`
    /// is `extension.failed`.
    pub fn guest(&mut self, origin: Origin, guest: Box<dyn Guest>) -> Result<(), Error> {
        self.register_guest(origin, guest, [0; 32], None, None, None)
    }

    /// [`Registrar::guest`] of a guest made by `make`, which makes it again for each job of its
    /// finders.
    pub fn guest_made(&mut self, origin: Origin, make: GuestMaker) -> Result<(), Error> {
        self.register_guest(origin, make(), [0; 32], Some(make), None, None)
    }

    /// Registers an outside guest as the loader gives it: `make` makes another instance of it, for
    /// the files of the formats it reads and the jobs of its finders, and `component` is the
    /// SHA-256 of what it runs.
    pub fn guest_loaded(
        &mut self,
        guest: Box<dyn Guest>,
        make: GuestMaker,
        component: [u8; 32],
    ) -> Result<(), Error> {
        self.register_guest(Origin::Outside, guest, component, Some(make), None, None)
    }

    /// Registers a module's extension: the guest `make` makes,
    /// again for each job of its finders and each file of its formats. It may do what a built-in
    /// one may. Its id is any free one of the form, the id of a built-in extension left out
    /// ([`crate::ViewWithout`]) among them. Its texts are its declaration's tables, in the
    /// languages View ships, of messages no table holds yet (`text.taken`); beside its own messages
    /// and codes (each `error-…` of its tables) it uses View's.
    pub fn guest_module(&mut self, make: GuestMaker) -> Result<(), Error> {
        self.register_guest(Origin::Module, make(), [0; 32], Some(make), None, None)
    }

    /// [`Registrar::guest_module`] of a guest and `own`, what the module registers beside it in
    /// Rust, under the guest's id, so its switch refuses that too:
    /// commands, tools, color picks and one attendant, their titles in the
    /// guest's own tables, and the gates of the tools the guest declares ([`Registrar::gate`]).
    /// `own` runs last in the registration; a refusal of it, or a panic, refuses the start. The two
    /// share a state by an `Arc` each captures: `make` runs again for each job of a finder and each
    /// open file.
    pub fn guest_module_with(&mut self, make: GuestMaker, own: OwnPart) -> Result<(), Error> {
        self.register_guest(Origin::Module, make(), [0; 32], Some(make), None, Some(own))
    }

    /// [`Registrar::guest_made`] of a built-in guest, with what reads its settings from the keys
    /// it kept before it became an extension.
    pub(crate) fn guest_built_in(
        &mut self,
        make: GuestMaker,
        before: Option<Before>,
    ) -> Result<(), Error> {
        self.register_guest(Origin::BuiltIn, make(), [0; 32], Some(make), before, None)
    }

    /// [`Registrar::guest_built_in`] of a guest beside which View registers `own` of its own
    /// under the guest's id, so the extension's switch off refuses it too.
    pub(crate) fn guest_built_in_with(
        &mut self,
        make: GuestMaker,
        before: Option<Before>,
        own: OwnPart,
    ) -> Result<(), Error> {
        self.register_guest(
            Origin::BuiltIn,
            make(),
            [0; 32],
            Some(make),
            before,
            Some(own),
        )
    }

    /// [`Registrar::take_guest`], what an outside guest's refusal names of its declaration cut
    /// ([`wire::cut_reason`]).
    fn register_guest(
        &mut self,
        origin: Origin,
        guest: Box<dyn Guest>,
        component: [u8; 32],
        make: Option<GuestMaker>,
        before: Option<Before>,
        own: Option<OwnPart>,
    ) -> Result<(), Error> {
        let taken = self.take_guest(origin, guest, component, make, before, own);
        taken.map_err(|mut error| {
            if origin == Origin::Outside {
                for (_, value) in &mut error.args {
                    *value = wire::cut_reason(value);
                }
            }
            error
        })
    }

    fn take_guest(
        &mut self,
        origin: Origin,
        guest: Box<dyn Guest>,
        component: [u8; 32],
        make: Option<GuestMaker>,
        before: Option<Before>,
        own: Option<OwnPart>,
    ) -> Result<(), Error> {
        let declaration =
            catch_unwind(AssertUnwindSafe(|| guest.declare())).map_err(|payload| {
                Error::new("extension.failed")
                    .arg("id", "?")
                    .arg("reason", crate::jobs::panic_message(payload.as_ref()))
            })?;
        let id = declaration.about.id.clone();
        let outside = |name: &str| {
            Error::new("extension.outside")
                .arg("id", &id)
                .arg("name", name)
        };
        let strange = |language: &str| match origin {
            Origin::Outside => outside(language),
            _ => Error::new("extension.failed").arg("id", &id).arg(
                "reason",
                format!("texts in `{language}`, which View does not ship"),
            ),
        };
        if !extension_id(&id) {
            return Err(outside(&id));
        }
        if origin == Origin::Outside {
            let first = id.split('.').next().unwrap_or_default();
            if VIEW_PREFIXES.contains(&first) || self.prefixes().contains(first) {
                return Err(outside(&id));
            }
            let own = format!("{id}.");
            let ids = (declaration.commands.iter().map(|c| &c.id))
                .chain(declaration.tools.iter().map(|t| &t.id))
                .chain(declaration.checks.iter().map(|c| &c.id))
                .chain(declaration.finders.iter().map(|f| &f.id))
                .chain(declaration.panels.iter().map(|p| &p.id))
                .chain(declaration.switches.iter().map(|s| &s.id))
                .chain(declaration.formats.iter().map(|f| &f.id))
                .chain(declaration.modes.iter().map(|m| &m.id));
            for declared in ids {
                if !declared.starts_with(&own) {
                    return Err(outside(declared));
                }
            }
            if let Some(place) = declaration.places.first() {
                return Err(outside(&place.id));
            }
            if declaration.sizes {
                return Err(outside("sizes"));
            }
            if declaration.comment_buttons {
                return Err(outside("comment_buttons"));
            }
            if declaration.opacity {
                return Err(outside("opacity"));
            }
            // It has no attendant, so nobody could ever ask for one.
            if !declaration.arrangements.is_empty() {
                return Err(outside("arrangements"));
            }
        }
        // The names of its own tables, and the codes it may fail with.
        let mut own_names = BTreeSet::new();
        let mut codes = ErrorCodes {
            native: origin.native(),
            prefix: match origin {
                Origin::Outside => format!("{id}."),
                _ => String::new(),
            },
            ..Default::default()
        };
        let mut texts = Vec::new();
        if origin != Origin::BuiltIn {
            let own = id.replace('.', "-");
            let titles = titles_of(&declaration);
            let tables: BTreeMap<_, _> = (declaration.texts.iter())
                .map(|t| (t.language.clone(), t.ftl.clone()))
                .collect();
            for (language, ftl) in tables {
                if !LANGUAGES.contains(&language.as_str()) {
                    return Err(strange(&language));
                }
                let stranger = |entry: &&str| !origin.native() && !owns(&own, &titles, entry);
                if let Some(entry) = entry_ids(&ftl).into_iter().find(stranger) {
                    return Err(outside(entry));
                }
                let ftl = keep(ftl);
                names_of(ftl, &mut own_names);
                codes.read(ftl);
                texts.push((Language::new(language), ftl));
            }
        }
        let names = match origin {
            Origin::Outside => Arc::new(RwLock::new(std::mem::take(&mut own_names))),
            _ => Arc::clone(self.native_names()),
        };
        // An extension from outside runs its own commands alone, which have none.
        let hints = Arc::clone(self.hints());
        let name = keep(id);
        let hosted = Arc::new(Hosted {
            id: name,
            origin,
            about: declaration.about.clone(),
            guest: Mutex::new(guest),
            stopped: Stop::default(),
            own_part: origin == Origin::Module && own.is_some(),
            modes: !declaration.modes.is_empty(),
            tools: declaration.tools.iter().map(|t| t.id.clone()).collect(),
            checks: declaration.checks.iter().map(|c| c.id.clone()).collect(),
            finders: (declaration.finders.iter())
                .map(|decl| Finder(keep(decl.id.clone())))
                .collect(),
            names,
            hints,
            codes,
            searched: Mutex::default(),
            read: Mutex::default(),
            marks: declaration.marks,
            sizes: declaration.sizes,
            comment_buttons: declaration.comment_buttons,
            opacity: declaration.opacity,
            commands: (declaration.commands.iter())
                .map(|c| c.id.clone())
                .collect(),
            tabs: (declaration.settings_tabs.iter())
                .map(|tab| {
                    let title = Text::Key(TextKey::message(&tab.title));
                    GuestTab {
                        id: keep(tab.id.clone()),
                        title,
                        place: tab.place,
                    }
                })
                .collect(),
            changes: Default::default(),
            icons: Default::default(),
            before,
            off: Mutex::default(),
            is_off: Default::default(),
            component,
        });
        for run in declaration.tools.iter().filter_map(|t| t.twice.clone()) {
            hosted.invocation(run)?;
        }
        self.admits(origin, name, &declaration, &texts, own.is_some())?;
        self.admits_formats(origin, name, &declaration, make.is_some())?;
        (self.native_names().write())
            .unwrap_or_else(PoisonError::into_inner)
            .extend(own_names);
        self.add(&Proxies {
            name,
            declaration,
            texts,
            hosted: Arc::clone(&hosted),
            make,
            own: std::cell::Cell::new(own),
        })?;
        self.keep_guest(hosted);
        Ok(())
    }
}

impl Registrar {
    /// Refuses, before any of it registers, what registering a guest's declaration would refuse,
    /// in the order [`Proxies`] registers it: its name taken; a table that does not parse or
    /// brings a text already present in a language View ships; of its commands, its modes and then its tools, an id outside the form
    /// or taken, a chord that is no key, the systems' menus own, plain Space or taken (by View, an
    /// extension before it or the guest itself), schemas that are not objects. So a guest
    /// registers whole or not at all, and the registrar takes the next guest after a refusal: the
    /// program's loader gives them one by one. Of an outside guest's panels also a context of a
    /// tool neither registered nor its own (`panel.context`), another outside guest's that comes
    /// later among them: in [`Session::set_points`], where View's and a module's are checked, it
    /// would stop the start.
    fn admits(
        &self,
        origin: Origin,
        name: &str,
        declaration: &wire::Declaration,
        texts: &[(Language, &'static str)],
        own_part: bool,
    ) -> Result<(), Error> {
        use crate::registry::is_id;
        self.name_free(name)?;
        for (language, ftl) in texts {
            crate::texts::Texts::new().add(name, language, ftl)?;
            for id in message_ids(ftl) {
                let key = TextKey::message(id);
                let tables = self.text_tables();
                if (LANGUAGES.iter()).any(|tag| tables.has(&Language::new(*tag), &key)) {
                    return Err(Error::new("text.taken")
                        .arg("id", id)
                        .arg("language", language.tag())
                        .arg("first", "View")
                        .arg("second", name));
                }
            }
        }
        let mut chords = Vec::new();
        let mut commands: Vec<&str> = Vec::new();
        let mut finders: Vec<&str> = Vec::new();
        for decl in &declaration.finders {
            let id = decl.id.as_str();
            // A native guest's finder may be one word, `<word>`: its frame's commands, `<word>.frame`
            // and `<word>.clear`, are ids still.
            let native_word = origin.native() && is_id(&format!("{id}.frame"));
            if !is_id(id) && !native_word {
                return Err(Error::new("point.name")
                    .arg("point", "finder")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.finder_source(id)).or_else(|| finders.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "finder")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            finders.push(id);
        }
        let frames: Vec<String> = (declaration.finders.iter())
            .flat_map(|f| [format!("{}.frame", f.id), format!("{}.clear", f.id)])
            .collect();
        for id in frames.iter().map(String::as_str) {
            let first =
                (self.registry().source(id)).or_else(|| commands.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("command.taken")
                    .arg("id", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            commands.push(id);
        }
        for decl in &declaration.commands {
            let id = decl.id.as_str();
            self.chord_free(name, &mut chords, decl.chord.as_ref(), id)?;
            if !is_id(id) {
                return Err(Error::new("command.id").arg("id", id).arg("source", name));
            }
            let first =
                (self.registry().source(id)).or_else(|| commands.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("command.taken")
                    .arg("id", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            for (which, schema) in [("settings", &decl.settings), ("output", &decl.output)] {
                let kind = schema.get("type").and_then(Value::as_str);
                if kind != Some("object") {
                    return Err(Error::new("command.schema")
                        .arg("id", id)
                        .arg("which", which)
                        .arg("type", kind.unwrap_or("none")));
                }
            }
            commands.push(id);
        }
        // A check asked of it is one of its own commands' alone: it answers for no other's.
        if let Some(id) = (declaration.checked.iter()).find(|id| !commands.contains(&id.as_str())) {
            let reason = format!("a check of `{id}`, no command it declares");
            return Err(Error::new("extension.failed")
                .arg("id", name)
                .arg("reason", reason));
        }
        let mut modes: Vec<&str> = Vec::new();
        for decl in &declaration.modes {
            let id = decl.id.as_str();
            self.chord_free(name, &mut chords, decl.chord.as_ref(), id)?;
            if !is_id(id) {
                return Err(Error::new("command.id").arg("id", id).arg("source", name));
            }
            let own = commands.contains(&id) || modes.contains(&id);
            if let Some(first) = (self.registry().source(id)).or_else(|| own.then_some(name)) {
                return Err(Error::new("command.taken")
                    .arg("id", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            modes.push(id);
        }
        // A mode shows the page by the outlines, and they are asked of a mode's owner alone.
        let outlines = declaration.treats.contains(&wire::Field::Outlines);
        if outlines == modes.is_empty() {
            let reason = match modes.first() {
                Some(id) => format!("the mode `{id}` without the field `outlines`"),
                None => "the field `outlines` without a mode".to_string(),
            };
            return Err(Error::new("extension.failed")
                .arg("id", name)
                .arg("reason", reason));
        }
        let mut tools: Vec<&str> = Vec::new();
        for decl in &declaration.tools {
            let id = decl.id.as_str();
            self.chord_free(name, &mut chords, decl.chord.as_ref(), id)?;
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "tool")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self
                .tools()
                .find(|(_, t)| t.id == id)
                .map(|(source, _)| source))
            .or_else(|| tools.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "tool")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            tools.push(id);
        }
        let mut checks: Vec<&str> = Vec::new();
        for decl in &declaration.checks {
            let id = decl.id.as_str();
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "check")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.checks())
                .find(|(_, check)| check.spec().id == id)
                .map(|(source, _)| source)
                .or_else(|| checks.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "check")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            checks.push(id);
        }
        let mut switches: Vec<&str> = Vec::new();
        for decl in &declaration.switches {
            let id = decl.id.as_str();
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "switch")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.switch_source(id)).or_else(|| switches.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "switch")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            switches.push(id);
        }
        let mut arrangements: Vec<&str> = Vec::new();
        for decl in &declaration.arrangements {
            let id = decl.id.as_str();
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "arrangement")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.arrangement_source(id))
                .or_else(|| arrangements.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "arrangement")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            arrangements.push(id);
        }
        let mut panels: Vec<&str> = Vec::new();
        for decl in &declaration.panels {
            let id = decl.id.as_str();
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "panel")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.panels())
                .find(|(_, panel)| panel.spec().id == id)
                .map(|(source, _)| source)
                .or_else(|| panels.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "panel")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            if decl.place == wire::PanelPlace::Structure {
                let two = (declaration.panels.iter().take(panels.len()))
                    .any(|before| before.place == decl.place);
                if two || !origin.native() {
                    return Err(crate::extension::no_place(id, name));
                }
                self.structure_free(id, name)?;
            }
            panel::check_title(name, decl)?;
            for context in &decl.contexts {
                let wire::PanelContext::Tool(tool) = context else {
                    continue;
                };
                let known =
                    tools.contains(&tool.as_str()) || self.tools().any(|(_, t)| t.id == tool);
                if origin == Origin::Outside && !known {
                    return Err(Error::new("panel.context")
                        .arg("panel", id)
                        .arg("context", tool)
                        .arg("source", name));
                }
            }
            panels.push(id);
        }
        // A panel's own window: its command one the extension registers (a built-in one's may be
        // View's own part, a module's one its own part registers: looked for once that has run).
        for own in (declaration.panels.iter()).filter_map(|decl| decl.window.as_ref()) {
            let runs = commands.contains(&own.command.as_str())
                || ((origin == Origin::BuiltIn || own_part) && is_id(&own.command));
            if !runs {
                return Err(Error::new("extension.failed")
                    .arg("id", name)
                    .arg("reason", no_window(own)));
            }
        }
        let mut tabs: Vec<&str> = Vec::new();
        let mut on_color: Option<&str> = None;
        for decl in &declaration.settings_tabs {
            let id = decl.id.as_str();
            if !origin.native() {
                return Err(Error::new("extension.outside")
                    .arg("id", name)
                    .arg("name", id));
            }
            if !is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "settings tab")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.guests().iter())
                .find(|guest| guest.tabs().iter().any(|tab| tab.id == id))
                .map(|guest| guest.id())
                .or_else(|| tabs.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "settings tab")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            tabs.push(id);
            // The news of a tab tells of one at a time ([`crate::News::SettingsTab`]).
            if decl.place == wire::SettingsPlace::Color
                && let Some(first) = on_color.replace(id)
            {
                return Err(Error::new("extension.failed").arg("id", name).arg(
                    "reason",
                    format!("two pages on the Color tab, `{first}` and `{id}`"),
                ));
            }
        }
        for (at, place) in declaration.places.iter().enumerate() {
            let (point, own) = match place.point {
                wire::PlacePoint::Tool => ("tool", &tools),
                wire::PlacePoint::Check => ("check", &checks),
                wire::PlacePoint::Panel => ("panel", &panels),
                _ => {
                    return Err(Error::new("extension.failed").arg("id", name).arg(
                        "reason",
                        format!("a point this View does not know, of `{}`", place.id),
                    ));
                }
            };
            let id = place.id.as_str();
            let again = (declaration.places.iter().take(at))
                .any(|other| (other.point, other.id.as_str()) == (place.point, id));
            let reason = match own.contains(&id) {
                false => format!("a place for the {point} `{id}`, none it declares"),
                true if again => format!("two places for the {point} `{id}`"),
                true => continue,
            };
            return Err(Error::new("extension.failed")
                .arg("id", name)
                .arg("reason", reason));
        }
        let first = (self.guests().iter()).find(|hosted| hosted.opacity);
        if let Some(first) = first.filter(|_| declaration.opacity) {
            return Err(Error::new("point.taken")
                .arg("point", "field")
                .arg("name", "opacity")
                .arg("first", first.id)
                .arg("second", name));
        }
        let mut fields = Vec::new();
        for own in declaration
            .treats
            .iter()
            .filter_map(|field| own_field(*field))
        {
            let first = (self.field_owner(own)).or_else(|| fields.contains(&own).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "field")
                    .arg("name", own.name())
                    .arg("first", first)
                    .arg("second", name));
            }
            fields.push(own);
        }
        Ok(())
    }

    /// Refuses, as [`Registrar::admits`], what registering a guest's formats would: an id outside
    /// the form or taken, a declaration [`format::refused`], or one [`format::disputed`] by another
    /// format; and any format of a guest nothing makes again, since each open file has instances of
    /// its own.
    fn admits_formats(
        &self,
        origin: Origin,
        name: &str,
        declaration: &wire::Declaration,
        made: bool,
    ) -> Result<(), Error> {
        let mut ids: Vec<&str> = Vec::new();
        for (at, decl) in declaration.formats.iter().enumerate() {
            let id = decl.id.as_str();
            if !crate::registry::is_id(id) {
                return Err(Error::new("point.name")
                    .arg("point", "format")
                    .arg("name", id)
                    .arg("source", name));
            }
            let first = (self.format_source(id)).or_else(|| ids.contains(&id).then_some(name));
            if let Some(first) = first {
                return Err(Error::new("point.taken")
                    .arg("point", "format")
                    .arg("name", id)
                    .arg("first", first)
                    .arg("second", name));
            }
            let none = (!made).then(|| format!("nothing makes a reader of the format `{id}`"));
            let disputed = || {
                (self.formats().map(format::Format::decl))
                    .chain(declaration.formats.iter().take(at))
                    .find_map(|other| format::disputed(decl, other))
            };
            let refused = none.or_else(|| format::refused(decl, origin));
            if let Some(reason) = refused.or_else(disputed) {
                return Err(Error::new("extension.failed")
                    .arg("id", name)
                    .arg("reason", reason));
            }
            ids.push(id);
        }
        Ok(())
    }

    /// Of a guest's declared chord, refuses one that is no key, one the systems' menus own, plain
    /// Space and one taken: by a command or a tool registered before, or declared before it by
    /// the same guest (`chords`, which takes it).
    fn chord_free<'d>(
        &self,
        name: &str,
        chords: &mut Vec<(Chord, &'d str)>,
        declared: Option<&wire::Chord>,
        id: &'d str,
    ) -> Result<(), Error> {
        use crate::extension::{reserved, space};
        let Some(declared) = declared else {
            return Ok(());
        };
        let c = chord(declared.clone()).map_err(|reason| {
            Error::new("extension.failed")
                .arg("id", name)
                .arg("reason", reason)
        })?;
        reserved(Some(c), id)?;
        space(Some(c), id)?;
        let first = (self.registry().by_chord(c).map(|s| s.id.as_str()))
            .or_else(|| self.tool_by_chord(c).map(|t| t.id))
            .or_else(|| chords.iter().find(|(o, _)| *o == c).map(|(_, id)| *id));
        if let Some(first) = first {
            return Err(Error::new("command.chord")
                .arg("chord", c)
                .arg("id", id)
                .arg("taken", first));
        }
        chords.push((c, id));
        Ok(())
    }
}

impl Session {
    /// The extension that would answer for the field of an ink's opacity in `window` now:
    /// the one that declared it, while it is on and not stopped
    /// and the window's inks are read in Simulation.
    pub fn opacity_by(&self, window: WindowId) -> Option<&'static str> {
        self.opacity_guest(window).map(|hosted| hosted.id)
    }

    fn opacity_guest(&self, window: WindowId) -> Option<&Arc<Hosted>> {
        let simulation =
            self.view(window)?.inks().overlay() == ifpdf_view_drawing::Overlay::Simulation;
        self.opacity_opener().filter(|_| simulation)
    }

    /// The extension that declared [`wire::Declaration::opacity`], while it is on and not stopped.
    fn opacity_opener(&self) -> Option<&Arc<Hosted>> {
        (self.listing.guests.iter())
            .find(|hosted| hosted.opacity)
            .filter(|hosted| hosted.stopped().is_none() && self.extension_on(hosted.id))
    }

    /// Whether printing methods may be added to the library and their kinds chosen, and an entry's
    /// percent acts: an extension opens it, whatever mode a window's inks are read in.
    pub(crate) fn methods_open(&self) -> bool {
        self.opacity_opener().is_some()
    }

    /// The field for the opacity of `ink`, asked of [`Session::opacity_by`]; none where there is
    /// nobody to ask or it gives none.
    pub fn opacity_field(&self, window: WindowId, ink: &str) -> Option<OpacityField> {
        let hosted = self.opacity_guest(window)?;
        let percent = self.view(window)?.inks().opacity(ink);
        let request = wire::Request::InkOpacity {
            window: window.0,
            ink: ink.to_string(),
            percent,
        };
        hosted.opacity_field(self, request)
    }

    /// The field for the opacity `method`, by its id, brings: `percent`, or what Semi-opaque begins
    /// with; none where no extension opens the library or it gives none.
    pub(crate) fn method_opacity(&self, method: &str, percent: u8) -> Option<OpacityField> {
        let request = wire::Request::MethodOpacity {
            method: method.to_string(),
            percent,
        };
        self.opacity_opener()?.opacity_field(self, request)
    }

    /// Tells the session's guests a window's news: a new
    /// document, another page, another frame, the window closed. A native guest hears it on or
    /// off, as View's own state did; an outside one only while on.
    /// A failure is the guest's alone.
    pub(crate) fn tell_guests(&self, window: WindowId, news: fn(u64) -> wire::Request) {
        for hosted in &self.listing.guests {
            if hosted.origin == Origin::Outside && !self.extension_on(hosted.id) {
                continue;
            }
            // Of the tab Differences only View's own extensions are told.
            if hosted.origin != Origin::BuiltIn && self.is_differences(window) {
                continue;
            }
            let mut reach = Look {
                id: hosted.id,
                session: self,
            };
            if let Err(error) = hosted.call(&mut reach, news(window.0)) {
                tracing::warn!(extension = hosted.id, %error, "extension's news failed");
            }
        }
    }

    /// Tells the extension `id` alone `news`, answered by [`wire::Response::Done`]: another answer
    /// stops it.
    pub(crate) fn tell_guest(&self, id: &str, news: wire::Request) {
        let Some(hosted) = self.listing.guests.iter().find(|hosted| hosted.id == id) else {
            return;
        };
        let mut reach = Look {
            id: hosted.id,
            session: self,
        };
        let name = match &news {
            wire::Request::SimulationOnOpenRefused { .. } => "simulation_on_open_refused",
            _ => "simulation_refused",
        };
        let error = match hosted.call(&mut reach, news) {
            Ok(wire::Response::Done) => return,
            Ok(_) => hosted.wrong(name),
            Err(error) => error,
        };
        tracing::warn!(extension = hosted.id, %error, "extension's news failed");
    }

    /// `tool` was picked in `window`, by itself or by its section opening: the guest owning it
    /// hears [`wire::Request::Shown`] (an answer but `Done` stops it), then its finders' searches
    /// of the window's pages are due again and their readings there planned again, as after one
    /// of its commands. Nothing for a tool of the core's.
    pub(crate) fn tell_shown(&mut self, window: WindowId, tool: &str) {
        let owner =
            (self.listing.guests.iter()).find(|hosted| hosted.tools.iter().any(|t| t == tool));
        let Some(hosted) = owner.cloned() else {
            return;
        };
        if !self.extension_on(hosted.id) {
            return;
        }
        let request = wire::Request::Shown {
            window: window.0,
            tool: tool.to_string(),
        };
        let mut reach = Look {
            id: hosted.id,
            session: self,
        };
        let error = match hosted.call(&mut reach, request) {
            Ok(wire::Response::Done) => None,
            Ok(_) => Some(hosted.wrong("shown")),
            Err(error) => Some(error),
        };
        if let Some(error) = error {
            tracing::warn!(extension = hosted.id, %error, "extension's news failed");
            return;
        }
        hosted.search_anew(window);
        (hosted.read.lock())
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(shown, _), _| *shown != window.0);
        for finder in &hosted.finders {
            finder::replan(&hosted, self, window, *finder, false);
        }
    }
}

#[cfg(test)]
impl Session {
    /// A test's request to the guest registered as `id`, handed to it by the one path (a panic or
    /// a stopping failure stops the guest as any call does) under a reach that refuses every
    /// query: what a guest answers for the tests of the crate alone and declares nowhere, such as
    /// the Size Gauge's `gauge.state` under its feature `testing`.
    /// Panics where no guest has that id.
    pub(crate) fn call_hosted_for_test(
        &self,
        id: &str,
        request: wire::Request,
    ) -> Result<wire::Response, Error> {
        struct Refused(&'static str);
        impl Reach for Refused {
            fn ask(&mut self, _: wire::Query) -> Result<wire::Answer, wire::Failure> {
                Err(failure(self.0, "a test's call reaches no query"))
            }
        }
        let hosted = (self.listing.guests.iter())
            .find(|hosted| hosted.id == id)
            .unwrap_or_else(|| panic!("no guest `{id}`"));
        hosted.call(&mut Refused(hosted.id), request)
    }

    /// View's answer to a guest's query that changes nothing, as the guest gets it, before it
    /// goes to an outside one as JSON.
    pub(crate) fn answer_for_test(&self, query: wire::Query) -> wire::Answer {
        self.answer_to("test", query)
    }

    /// The answer to a query of the extension `id`.
    pub(crate) fn answer_to(&self, id: &str, query: wire::Query) -> wire::Answer {
        look(id, self, query).expect("an answer")
    }

    /// What tells a piece read in `window` from another.
    pub(crate) fn piece_key_for_test(
        &self,
        window: WindowId,
        piece: &wire::Piece,
    ) -> Option<(u64, u64)> {
        finder::GuestFinder::piece_key(self, window, piece)
    }
}

#[cfg(test)]
impl Hosted {
    /// A request of a test of the crate, its queries answered by the session as a tool's are, but
    /// the tool in hand, which is `tool`.
    pub(crate) fn ask_as(
        &self,
        session: &Session,
        tool: &str,
        request: wire::Request,
    ) -> Result<wire::Response, Error> {
        struct As<'s> {
            look: Look<'s>,
            tool: &'s str,
        }
        impl Reach for As<'_> {
            fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
                match query {
                    wire::Query::Tool { .. } => Ok(wire::Answer::Tool(Some(self.tool.to_string()))),
                    query => self.look.ask(query),
                }
            }
        }
        let look = Look {
            id: self.id,
            session,
        };
        self.call(&mut As { look, tool }, request)
    }
}

/// Marks the first column of every row's cells in `content` as the Inkspector's Original.
fn first_is_original(content: &mut Content) {
    match content {
        Content::List(items) | Content::Row { items, .. } => {
            items.iter_mut().for_each(first_is_original);
        }
        Content::Cells { original, .. } => *original = true,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest's key `<id>.<attribute>` is the message's attribute its table holds, as View's own
    /// keys write it (`wire_text`); an attribute its table does not hold refuses the text.
    #[test]
    fn a_key_with_a_dot_names_an_attribute() {
        let mut names = BTreeSet::new();
        names_of("probe-big = Big { $n }\n    .tip = Tip\n", &mut names);
        let key = TextKey {
            attribute: Some("tip"),
            ..TextKey::message("probe-big")
        };
        let read = text_of(&names, wire_text(Text::Key(key.clone())));
        assert_eq!(read, Ok(Text::Key(key)));
        let plain = text_of(&names, wire::Text::Key("probe-big".to_string()));
        assert_eq!(plain, Ok(Text::Key(TextKey::message("probe-big"))));
        let args = vec![("n".to_string(), "2".to_string())];
        let message = wire::Text::Message {
            key: "probe-big".to_string(),
            args,
        };
        assert!(text_of(&names, message).is_ok(), "its argument still read");
        let stranger = text_of(&names, wire::Text::Key("probe-big.title".to_string()));
        assert!(stranger.is_err(), "{stranger:?}");
    }
}
