//! ifPDF View, the application: windows side by side, the page in the middle of each (`ifpdf_page`),
//! menus and hot keys from the command registry, drops; it builds the tools' boxes over the page and
//! the panels' content of the extension points (`ifpdf_view_commands`). It alone holds the windowing,
//! the graphics layer, accessibility and native menus, and shares the toolkit (Masonry) with the look
//! and its widgets, `ifpdf_ui`, the page, `ifpdf_page`, and the window of a program without a document,
//! `ifpdf_window` (G1); no public item of it names one of their types (G3).
//!
//! The builder of declared content stands in `ifpdf_window`; what View adds to it, its own kinds and the
//! messages of its controls, is in `view_kinds`, which the rest of View calls as `content`.
//!
//! It never does the work of the other crates: commands, jobs and the session live in
//! `ifpdf_view_commands`, documents in `ifpdf_view_document`, pictures in `ifpdf_view_drawing`,
//! the host contract in `ifpdf_view_host`. Every test of the window is a headless picture
//! against a stored one (principle 7).
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G2, the contract stands alone: `ifpdf-view-host` depends on no engine crate and no other
//!   crate of View.
//! - G3, foreign types stay inside: no public item names a type of the toolkit, the graphics
//!   layer or the platform; types of `serde`, `serde_json` and `schemars` are the allowed data
//!   border. Between the crates that hold the toolkit its types may pass; nothing a program above is
//!   given names one, so no item of `ifpdf-ui` is handed on publicly.
//! - G4, lints and panics: no `unsafe`; outside tests no `unwrap`, `expect`, `panic!` or
//!   indexing that can panic; panics unwind, and the job and command borders catch them.
//!   This crate denies `unsafe` rather than forbids it: platform code that needs it takes a
//!   local `allow` with a `SAFETY` note.
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!
//!

#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use callout::Target;
pub use export::ExportError;
use ifpdf_page::{body, surface};
use ifpdf_view_commands::updates::UpdateCommands;
use ifpdf_view_commands::{
    ENGLISH_TEXTS, Error, Extension, Language, RUSSIAN_TEXTS, Registrar, TextKey, Texts, Values,
    ViewWithout,
};
pub use ifpdf_view_help::site::Stamp;
use ifpdf_view_help::{Added, Help};
use ifpdf_view_updates::{Source, System, replace};
pub use scene::{Look, Picture, SceneError, draw_scene};

mod about_window;
mod app;
mod callout;
mod canvas;
mod clipboard;
mod copies;
mod dialog;
mod ending;
mod export;
mod file_question;
mod frame;
#[cfg(test)]
mod hang_tests;
mod help_pictures;
mod help_select;
mod help_window;
mod keys;
mod licenses;
mod log_window;
mod logo;
mod menu;
mod middle;
#[cfg(test)]
mod notice_tests;
mod open_picker;
mod page_fields;
mod page_ties;
mod panel_window;
mod picker;
mod platform;
mod pointer;
mod program_log;
mod question;
mod renderer;
mod report_shot;
mod report_window;
#[cfg(test)]
mod rows_tests;
mod scene;
mod settings_window;
mod shell;
mod shortcuts_page;
#[cfg(test)]
mod shortcuts_tests;
#[cfg(test)]
mod source;
mod start_error;
mod store;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod update_window;
mod view;
mod view_kinds;
mod widgets;
mod windows;

pub(crate) use ifpdf_window::inner::{
    content as builder, fields, focus, hold, key_events, panel_root, second_press, shown,
};
pub(crate) use view_kinds as content;

/// What the example `displays` prints: each display
/// winit lists, as View describes it. Not an interface of the library.
#[doc(hidden)]
pub fn displays_report(event_loop: &masonry_winit::winit::event_loop::ActiveEventLoop) -> String {
    platform::display::report(event_loop)
}

/// ifPDF View's application ID, reverse DNS after the domain `ifpdf.app`: the macOS bundle
/// identifier, the Wayland app ID, the name of the desktop entry and the AppStream ID.
/// Permanent once released: the system's record of the
/// application and its association hang on it. View's own settings and tiles do not; they follow
/// [`Identity::id`].
pub const APP_ID: &str = "app.ifpdf.view";

/// Who the application is: its id, name, version and build, its author and site. An application
/// built on View (an extension that replaces View's identity) starts with its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// A stable id of the application, of `[a-z0-9-]`.
    pub id: String,
    /// The application ID the system knows it by (reverse DNS, as [`APP_ID`]): on Linux, each
    /// window's Wayland app ID, which matches the window to its desktop entry; `None`: no such ID.
    pub app_id: Option<&'static str>,
    /// The name a person sees: in the menus, the messages, the help, the About window and what
    /// `--version` writes.
    pub name: String,
    /// The picture of its About window; `None`: the window shows none. The icons of its windows, of
    /// the taskbar and of the Dock come from the program's own package instead: resource 1 of its
    /// `.exe` on Windows, the desktop entry [`Identity::app_id`] names on Linux, its bundle on
    /// macOS.
    pub icon: Option<Icon>,
    pub version: String,
    /// The release build it is of; `None`: a development build.
    pub build: Option<Build>,
    /// The commit git told a release build with no commit given: 12 digits, then `-dirty` where a
    /// file was changed after it (`build.rs`); `None`: not known.
    pub source: Option<String>,
    /// Who made it, for the About window, its copied lines and `--version`; `None`: no such line.
    pub author: Option<Author>,
    /// Its site, which the About window's link opens and under which the help on the web is opened,
    /// at `<site>/view/help` and `<site>/view/whats-new`, in Russian under `<site>/ru`
    /// (`ifpdf_view_help::site::web_address`): from the code alone, never from a file or a command.
    /// `None`: no link in About, and no Help on the Web in the Help menu or the Help window.
    pub site: Option<&'static str>,
    /// Where a report of a problem goes (Help › Report a Problem…).
    pub reports: Reports,
}

/// Where a report of a problem goes, from the code alone: the upload
/// page (`None`: the application's site names it) and the report service (`None`: no Send, the
/// window tells where to upload the saved zip). View's own names its live service and its web
/// form, from the code alone.
///
/// A program built on View may give a `listener` too: it then hears of each report the service
/// took, may put its own lines into the Report window, and may give an address of
/// [`Identity::site`]'s origin in place of the report's link. View's own has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reports {
    pub page: Option<&'static str>,
    pub service: Option<ifpdf_view_commands::problem::send::Service>,
    pub listener: Option<ifpdf_view_commands::problem::listener::Listener>,
}

impl Identity {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        version: impl Into<String>,
    ) -> Identity {
        Identity {
            id: id.into(),
            app_id: None,
            name: name.into(),
            icon: None,
            version: version.into(),
            build: None,
            source: None,
            author: None,
            site: None,
            reports: Reports::default(),
        }
    }



    pub fn view() -> Identity {
        Identity {
            build: Build::read(
                option_env!("IFPDF_VIEW_BUILD"),
                option_env!("IFPDF_VIEW_COMMIT"),
                option_env!("IFPDF_VIEW_COMMIT_TIME"),
            ),
            source: option_env!("IFPDF_VIEW_SOURCE").map(str::to_string),
            author: Some(Author {
                name: "Ilya Fisyuk".to_string(),
                written: vec![(Language::RUSSIAN, "Илья Фисюк".to_string())],
                site: Some("https://fisyuk.com"),
            }),
            site: Some("https://ifpdf.app"),
            app_id: Some(APP_ID),
            icon: Some(Icon::view()),
            reports: Reports {
                page: Some("https://report.ifpdf.app/"),
                service: Some(ifpdf_view_commands::problem::send::Service {
                    origin: "https://report.ifpdf.app",
                    product: ifpdf_view_commands::problem::PRODUCT,
                }),
                listener: None,
            },
            ..Identity::new("ifpdf-view", "ifPDF View", env!("CARGO_PKG_VERSION"))
        }
    }
}

/// The picture of a program's About window ([`Identity::icon`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Icon(pub(crate) logo::Kind);

impl Icon {
    /// The program's own: a square PNG of 176 to 1024 pixels a side, shown 88 points wide. Another
    /// file refuses the start.
    pub const fn png(file: &'static [u8]) -> Icon {
        Icon(logo::Kind::Png(file))
    }

    /// ifPDF View's own, which may stand for ifPDF View alone (`logo.rs`).
    const fn view() -> Icon {
        Icon(logo::Kind::View)
    }
}

impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            logo::Kind::View => write!(f, "Icon(View)"),
            logo::Kind::Png(file) => write!(f, "Icon(PNG of {} bytes)", file.len()),
        }
    }
}

/// Who made the application: the name, as other languages write it, and the author's site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    /// The name in English, and in every language with none of its own.
    pub name: String,
    /// The name in other languages.
    pub written: Vec<(Language, String)>,
    /// The author's site, which the name in the About window opens, as the application's site
    /// is: from the code alone, never from a file or a command; `None`: the name is plain text.
    /// Copy and `--version` write the name alone.
    pub site: Option<&'static str>,
}

impl Author {
    /// The name as `language` writes it.
    pub fn name_in(&self, language: &Language) -> &str {
        let written = self.written.iter().find(|(other, _)| other == language);
        written.map_or(self.name.as_str(), |(_, name)| name.as_str())
    }
}

/// A release build: the commit it is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// How many commits lead to the commit, itself among them: a later one has more.
    pub number: u32,
    /// The commit's name in hexadecimal digits, 12 or more.
    pub commit: String,
    /// The commit's time in its own zone, as `git show -s --format=%cI` writes it.
    pub time: String,
}

impl Build {
    /// The build of the three given; `None` unless every one of them reads well.
    pub fn read(number: Option<&str>, commit: Option<&str>, time: Option<&str>) -> Option<Build> {
        let (number, commit, time) = (number?.parse().ok()?, commit?, time?);
        let named = commit.len() >= 12 && commit.bytes().all(|digit| digit.is_ascii_hexdigit());
        (named && about_window::date(time).is_some()).then(|| Build {
            number,
            commit: commit.to_string(),
            time: time.to_string(),
        })
    }
}

/// Why the application did not run, or not on.
#[non_exhaustive]
#[derive(Debug)]
pub enum RunError {
    /// An extension was refused at the start.
    Start(Error),
    /// The windowing system refused, with its message.
    Windowing(String),
    /// The graphics of the windows did not start.
    Graphics {
        /// Whether the system has a graphics driver at all.
        driver: bool,
        /// What was refused, in the words of the graphics library.
        detail: String,
    },
    /// The graphics device of a program that ran was lost, and there was no other.
    GraphicsLost {
        /// Whether the next start opens the files where they were.
        kept: bool,
    },
    /// `--draw-scene` stopped, with its line.
    Scene(String),
    /// The first argument is an option the program does not have.
    Option {
        /// The argument as it was given.
        given: String,
        /// The options it has, as `--help` writes them.
        options: String,
    },
    /// A parameter of the program ([`App::parameter`]) is given wrong. The value is in none of
    /// this: it may be somebody's data, and the words go to a log.
    Parameter {
        /// Without the hyphens.
        name: &'static str,
        /// What is wrong with it, in English.
        fault: &'static str,
        /// The options the program has, as `--help` writes them.
        options: String,
    },
}

impl RunError {
    /// The exit code `main` ends the program with: 2 for a wrong command line, 1 for a start that
    /// failed or graphics lost for good.
    pub fn exit_code(&self) -> u8 {
        match self {
            RunError::Option { .. } | RunError::Parameter { .. } => 2,
            RunError::Start(_)
            | RunError::Windowing(_)
            | RunError::Graphics { .. }
            | RunError::GraphicsLost { .. }
            | RunError::Scene(_) => 1,
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Start(error) => write!(f, "the application did not start: {error}"),
            RunError::Windowing(why) => write!(f, "the windowing system refused: {why}"),
            RunError::Graphics { driver: false, .. } => write!(f, "no graphics driver was found"),
            RunError::Graphics { detail, .. } => write!(f, "the graphics did not start: {detail}"),
            RunError::GraphicsLost { .. } => {
                write!(f, "the graphics device was lost, and there is no other")
            }
            RunError::Scene(line) => write!(f, "{line}"),
            RunError::Option { given, options } => {
                write!(f, "unknown option {given}\n\n{options}")
            }
            RunError::Parameter {
                name,
                fault,
                options,
            } => write!(f, "option --{name}: {fault}\n\n{options}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Returns a hook that asks mimalloc to collect the calling thread's heap and, on every thread but
/// the interface's, to purge empty arena chunks back to the OS.
/// On the interface thread the purge is not forced: the chunks its collect empties are left to the
/// next purge, another thread's or the allocator's own.
pub fn mimalloc_collect() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(platform::memory::collect)
}

/// Joins the console of the process that started the program, if it has one: standard output and
/// error then go to it, unless the starting process gave others
/// (<https://learn.microsoft.com/en-us/windows/console/attachconsole>, Remarks). Call it first in
/// `main`, before anything is written. It is for a program of the window subsystem, which Windows
/// gives no console; outside Windows it does nothing.
pub fn join_terminal() {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        // SAFETY: a call without pointers; it fails where the starting process has no console or
        // the program has its own (a debug build), and the program goes on as it is.
        #[allow(unsafe_code)]
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

/// What brings the program's outside extensions ([`App::with_loader`]).
type Load = Box<dyn FnOnce(&mut Registrar, &Path)>;

/// Where the program's updates come from ([`App::updates`]).
#[derive(Clone)]
pub(crate) struct Updates {
    pub(crate) source: Arc<dyn Source>,
    pub(crate) channel: &'static str,
    pub(crate) keys: &'static [[u8; 32]],
}

impl Updates {


    fn line(&self) -> Option<String> {
        let address = self.source.address().map(|address| format!("={address}"));
        let address = address.unwrap_or_default();
        (!self.keys.is_empty()).then(|| format!("updates: {}{address}", self.channel))
    }
}

/// A parameter of a program built on View: `--<name> <value>` before the files
/// ([`App::parameter`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    /// Without the hyphens: `[a-z][a-z0-9-]*`, at most 64 bytes.
    pub name: &'static str,
    /// What stands for the value in `--help`: `<number>`.
    pub value: &'static str,
    /// What it is for, a line of `--help`, in English as the rest of it.
    pub about: &'static str,
}

/// The most bytes of a parameter's name.
pub(crate) const NAME: usize = 64;
/// The most parameters of one program.
pub(crate) const PARAMETERS: usize = 16;
/// The most bytes of one value.
pub(crate) const VALUE: usize = 4096;
/// The options every program has, without the hyphens: no parameter may be named so.
const OWN_OPTIONS: [&str; 4] = ["help", "version", "draw-scene", "finish-update"];

/// Whether `name` has the form of a parameter's name.
pub(crate) fn names_a_parameter(name: &str) -> bool {
    let rest = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    name.len() <= NAME
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.bytes().all(rest)
}

/// The application: its identity and the registrar of its extensions, View's own first.
pub struct App {
    identity: Identity,
    parameters: Vec<Parameter>,
    registrar: Registrar,
    /// A refusal of View's own extension, reported by `extension` and `run`.
    refused: Option<Error>,
    /// Optional allocator collect hook wired into the job pool, drop thread, and UI poll.
    reclaim: Option<Arc<dyn Fn() + Send + Sync>>,
    /// What modules add to the help, and View's with it; none: nothing is added.
    added: Vec<Added>,
    help: Option<Help>,
    load: Option<Load>,
    updates: Option<Updates>,
}

impl App {
    /// The application with View's own extension registered.
    pub fn new(identity: Identity) -> App {
        App::without(identity, &[])
    }

    /// [`App::new`] without the built-in extensions named, whose ids a module's own may then take
    /// ([`Registrar::guest_module`], [`ViewWithout`]); an id no built-in extension has refuses the
    /// start.
    pub fn without(identity: Identity, ids: &'static [&'static str]) -> App {
        let mut registrar = Registrar::new();
        registrar.program(&identity.id, &identity.name);
        let refused = registrar.add(&ViewWithout(ids)).err();
        App {
            identity,
            parameters: Vec::new(),
            registrar,
            refused,
            reclaim: None,
            added: Vec::new(),
            help: None,
            load: None,
            updates: None,
        }
    }

    /// Registers an allocator collection hook called across workers, drop threads, and the UI
    /// thread after documents or cached tiles are freed.
    pub fn with_reclaim(mut self, collect: Arc<dyn Fn() + Send + Sync>) -> App {
        self.reclaim = Some(collect);
        self
    }

    /// What brings the program's outside extensions, called once as its window starts: after View's
    /// own extensions and every [`App::extension`], before the registrar gives its points, with the
    /// folder `extensions` of the application [`Identity::id`], which may not exist. Not called for
    /// `--version` and `--draw-scene`, nor by a test's bench, nor where the system names no folder.
    /// It gives each guest to [`Registrar::guest_loaded`] and tells each refusal by
    /// [`Registrar::refused`]: nothing it finds stops the start. A second one takes its place.
    pub fn with_loader(mut self, load: impl FnOnce(&mut Registrar, &Path) + 'static) -> App {
        self.load = Some(Box::new(load));
        self
    }

    /// Registers an extension after the ones before it; a refusal stops the start.
    pub fn extension(mut self, extension: impl Extension) -> Result<App, Error> {
        if let Some(error) = self.refused.take() {
            return Err(error);
        }
        self.registrar.add(&extension)?;
        Ok(self)
    }

    /// Adds a module's help; a refusal stops the start, as [`App::extension`]'s does.
    pub fn help(mut self, added: Added) -> Result<App, Error> {
        if let Some(error) = self.refused.take() {
            return Err(error);
        }
        self.added.push(added);
        self.help = Some(Help::joined(&self.added)?);
        Ok(self)
    }

    /// Where the program's updates come from: the source, the row of builds the program moves with,
    /// of `[a-z0-9-]`, and the public halves of the keys it trusts. The signed text of an update
    /// must name [`Identity::id`] as its product and this very channel. Without a call, or with no
    /// key, the program looks for no updates: it has no menu item, no tab in the settings, no
    /// window for them, and makes no request. A second call takes the place of the first.
    ///
    /// View's own program names the ready source by [`built`](ifpdf_view_updates::built::built)
    /// with `ifpdf_view_updates::KEYS`; a program that takes View as a library names its own
    /// source or the ready one at its own address, and its own keys or View's.
    pub fn updates(
        mut self,
        source: Arc<dyn Source>,
        channel: &'static str,
        keys: &'static [[u8; 32]],
    ) -> App {
        self.updates = Some(Updates {
            source,
            channel,
            keys,
        });
        self
    }

    /// Gives the program a parameter of its own, called once for each: `--<name> <value>`, any of
    /// them in any order before the files, `acme-proof --job 17 a.pdf`. What a start gave is told
    /// to every attendant by [`Attendant::started`](ifpdf_view_commands::Attendant::started), with
    /// the files and the window of that start, also where a running copy of the program took it.
    ///
    /// On macOS a running copy takes a start from a new process of the program alone: `open -n -a
    /// <program> <file> --args --job 17`, the same by `NSWorkspace` with a new instance, or the
    /// file in the bundle. Without `-n` beside a running copy the file comes and the value does
    /// not, and nobody can tell that there was one; with none running both come. A caller in a
    /// sandbox can give no arguments
    /// (<https://developer.apple.com/documentation/appkit/nsworkspace/openconfiguration/arguments>),
    /// and a double click and Open With carry files alone.
    ///
    /// The argument after the name is the value whatever it looks like, an empty one too; there is
    /// no form `--<name>=<value>`. A start without a value, with one given twice, over 4096 bytes
    /// or not Unicode ends with an error that does not hold the value.
    ///
    /// Refused, and the start stops: a name of another form than [`Parameter::name`] says, one
    /// named before, `help`, `version`, `draw-scene`, `finish-update`, a 17th parameter.
    ///
    /// A value is foreign text and no secret. On Linux every user of the machine can read a command
    /// line by default (<https://man7.org/linux/man-pages/man5/proc.5.html>, `hidepid=0`). View
    /// neither runs a value nor keeps it nor writes it into a log; what the program does with one,
    /// it checks itself.
    pub fn parameter(mut self, parameter: Parameter) -> Result<App, Error> {
        if let Some(error) = self.refused.take() {
            return Err(error);
        }
        let name = parameter.name;
        let reason = if !names_a_parameter(name) {
            "is not of the form [a-z][a-z0-9-]*, at most 64 bytes"
        } else if OWN_OPTIONS.contains(&name) {
            "is an option of every program"
        } else if self.parameters.iter().any(|named| named.name == name) {
            "is named twice"
        } else if self.parameters.len() == PARAMETERS {
            "is over the 16 a program may have"
        } else {
            self.parameters.push(parameter);
            return Ok(self);
        };
        let reason = format!("the parameter {name:?} {reason}");
        Err(program_failed(&self.identity, reason))
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn registrar(&self) -> &Registrar {
        &self.registrar
    }

    /// Writes the help and What's New of this program for a site into a new `folder`: HTML
    /// fragments, the pictures, the search and What's New as JSON, and the index, in the form the
    /// doc comment of `ifpdf_view_help::site` gives. The caller builds the `App` as its program
    /// does, [`App::updates`] included: the pages of commands and keys then name what that program
    /// has. What [`App::with_loader`] would bring is the user's and is not loaded.
    ///
    /// - No window, no GPU, no network. It needs the system's fonts: the pictures look as they do
    ///   on that system, and the bytes are the same on one version of it.
    /// - The same sources and `stamp` give the same bytes: no day or time enters, but for the days
    ///   of the entries, which git gave when View was built.
    /// - The pictures are drawn by as many threads as the machine has cores, at most eight.
    /// - An error, never a panic: [`ExportError::Help`] names every problem found. `folder` must
    ///   not be there and the folder it stands in must; everything is made in memory first, and a
    ///   folder that could not be written whole is removed.
    pub fn export_help(self, stamp: &Stamp, folder: &Path) -> Result<(), ExportError> {
        if let Some(error) = self.refused {
            return Err(ExportError::Start(error));
        }
        let help = self.help.as_ref().unwrap_or_else(|| Help::builtin());
        let (registrar, _) =
            with_updates(self.registrar, self.updates).map_err(ExportError::Start)?;
        export::export(help, &registrar, &self.identity.name, stamp, folder)
    }

    /// Opens one window with the main view, opens the first path of the command line in it and
    /// runs until the windowing system ends. With `--version` first on the command line it
    /// writes what its file is (the name, the version, the build and the engine; where it looks
    /// for updates, if it does) and returns; with `--help` or `-h` first, its options;
    /// with `--draw-scene` first it draws the help's scenes named after it (`scene.rs`) and
    /// returns. Another option first is an error ([`RunError::exit_code`]); a first `--` ends the
    /// options. The program's own parameters ([`App::parameter`]) may stand before `--version`,
    /// `--help`, `-h`, `--` and the files, but not before `--draw-scene`. Of outside extensions it
    /// loads those [`App::with_loader`] brings, else none. A start that failed, or graphics lost for
    /// good, is told on the screen too, where nobody reads the standard error (`start_error`).
    pub fn run(self) -> Result<(), RunError> {
        let identity = self.identity.clone();
        // The lock of the output ends with this statement: the window runs without it.
        let launch = self.launch(std::env::args_os().skip(1), &mut std::io::stdout().lock());
        let ran = launch.and_then(|launch| launch.map_or(Ok(()), app::run));
        ran.inspect_err(|error| {
            let log = program_log::current();
            if let Some(log) = log {
                let what = match error {
                    RunError::GraphicsLost { .. } => "the program ends",
                    _ => "no start",
                };
                log.tell(tracing::Level::ERROR, &format!("{what}: {error}"));
            }
            start_error::show(&identity, error, log.map(|log| log.path()));
        })
    }

    /// The helper of an update (`ifpdf_view_updates::replace`): a copy of the program's file, on
    /// macOS of its whole bundle, that exchanges the installed program once that has ended. What
    /// fails is in its log and, for the next start, in the state folder.
    fn finish_update(&self, plan: Option<PathBuf>) {
        let platform = menu::Platform::current();
        let name = |name: &str| std::env::var_os(name);
        let logs = store::log_folder(&self.identity.id, platform, name);
        let tiles = store::cache_folder(&self.identity.id, platform, name);
        let above = |folder: &Option<PathBuf>| folder.as_deref()?.parent().map(PathBuf::from);
        let (Some(plan), Some(updates), Some(state), Some(cache), Some(file)) = (
            plan,
            self.updates
                .as_ref()
                .filter(|updates| !updates.keys.is_empty()),
            above(&logs),
            above(&tiles),
            platform::replace::program(),
        ) else {
            return;
        };
        // The helper runs from the exchange folder: on Windows and for the Linux archive its file
        // lies outside its package, on macOS in a bundle of its own. The system named here is the
        // only one on each that it exchanges.
        let system = match std::env::consts::OS {
            "macos" => System::MacosUniversal,
            "windows" => System::WindowsX64,
            _ => System::LinuxX64Archive,
        };
        let own = replace::Own {
            asked: ifpdf_view_updates::Asked {
                product: &self.identity.id,
                channel: updates.channel,
                system,
                version: &self.identity.version,
                number: self.identity.build.as_ref().map_or(0, |build| build.number),
                language: "en",
            },
            keys: updates.keys,
            file: &file,
            state: &state,
            cache: &cache,
        };
        let limits = replace::Limits::default();
        let (input, output) = (std::io::stdin(), std::io::stdout());
        let _ = replace::finish(
            &plan,
            &own,
            &platform::replace::Here,
            &limits,
            input,
            output,
        );
    }

    /// [`App::launch_on`] this system.
    fn launch(
        self,
        arguments: impl Iterator<Item = OsString>,
        out: &mut dyn Write,
    ) -> Result<Option<Launch>, RunError> {
        self.launch_on(cfg!(target_os = "macos"), arguments, out)
    }

    /// Answers `--version`, `--help` and `--draw-scene` to `out`: `None`; else what the window
    /// starts from, the files and the values of the command line with it.
    fn launch_on(
        self,
        macos: bool,
        arguments: impl Iterator<Item = OsString>,
        out: &mut dyn Write,
    ) -> Result<Option<Launch>, RunError> {
        if let Some(error) = self.refused {
            return Err(RunError::Start(error));
        }
        if let Some(reason) = self.identity.icon.and_then(|icon| logo::refused(icon.0)) {
            return Err(RunError::Start(program_failed(&self.identity, reason)));
        }
        let mut arguments = arguments.peekable();
        // Before everything else: the helper of an update draws nothing and loads nothing.
        if arguments
            .next_if(|first| first == replace::ARGUMENT)
            .is_some()
        {
            self.finish_update(arguments.next().map(PathBuf::from));
            return Ok(None);
        }
        if arguments.next_if(|first| first == "--draw-scene").is_some() {
            let drawn = scene::command_line(arguments, out).map_err(RunError::Scene);
            return drawn.map(|()| None);
        }
        let help_text = || {
            let text = options(program().as_deref(), &self.identity.id);
            with_parameters(text, &self.parameters)
        };
        let mut line: Vec<OsString> = arguments.collect();
        let values = match values(&self.parameters, &mut line, macos) {
            Ok(values) => values,
            Err((name, fault)) => {
                return Err(RunError::Parameter {
                    name,
                    fault,
                    options: help_text(),
                });
            }
        };
        let first = line.first().cloned().unwrap_or_default();
        let asked = asked(&first, macos);
        if asked == Asked::Version {
            let text = about_window::of_the_file(&self.identity, self.registrar.text_tables());
            // A closed pipe is no fault of the program's.
            let updates = self.updates.as_ref().and_then(Updates::line);
            let text = [Some(text), updates].into_iter().flatten();
            let text = text.collect::<Vec<_>>().join("\n");
            let _ = writeln!(out, "{text}").and_then(|()| out.flush());
            return Ok(None);
        }
        if asked == Asked::Options {
            let _ = writeln!(out, "{}", help_text()).and_then(|()| out.flush());
            return Ok(None);
        }
        if asked == Asked::Unknown {
            let mut given = first.to_string_lossy().into_owned();
            // Meant as a parameter, perhaps: then a value stands after it.
            if !self.parameters.is_empty() {
                given.truncate(given.find('=').unwrap_or(given.len()));
            }
            return Err(RunError::Option {
                given,
                options: help_text(),
            });
        }
        // The Help window and its pictures' thread have it as long as the process lives.
        let help = match self.help {
            Some(help) => &*Box::leak(Box::new(help)),
            None => Help::builtin(),
        };
        let (registrar, updates) =
            with_updates(self.registrar, self.updates).map_err(RunError::Start)?;
        let (identity, reclaim) = (self.identity, self.reclaim);
        let mut launch = Launch::new(identity, help, reclaim, registrar, self.load);
        launch.updates = updates;
        launch.files = files(line.into_iter(), macos);
        launch.values = values;
        launch.named = self.parameters.iter().map(|own| own.name).collect();
        Ok(Some(launch))
    }
}

/// The refusal of what the program itself is given wrong, in words for its author.
fn program_failed(identity: &Identity, reason: impl fmt::Display) -> Error {
    Error::new("extension.failed")
        .arg("id", &identity.id)
        .arg("reason", reason)
}

/// The registrar with the commands of the updates, only for a program that looks for some: where the
/// source has a key. Another source is dropped.
fn with_updates(
    mut registrar: Registrar,
    updates: Option<Updates>,
) -> Result<(Registrar, Option<Updates>), Error> {
    let updates = updates.filter(|updates| {
        let looks = !updates.keys.is_empty();
        if !looks {
            tracing::info!("a source of updates without a key: the program looks for none");
        }
        looks
    });
    if updates.is_some() {
        registrar.add(&UpdateCommands)?;
    }
    Ok((registrar, updates))
}

pub(crate) use launch::Launch;

/// In a module of its own, so that nothing else of the crate reaches the registrar.
mod launch {
    use super::{Arc, Help, Identity, Load, Path, PathBuf, Registrar, Values};

    /// What the window starts from. Its registrar leaves it by [`Launch::into_registrar`] alone, so
    /// the program's loader runs before the points are given.
    pub(crate) struct Launch {
        pub(crate) identity: Identity,
        pub(crate) help: &'static Help,
        pub(crate) reclaim: Option<Arc<dyn Fn() + Send + Sync>>,
        /// Where its updates come from, with a key.
        pub(crate) updates: Option<super::Updates>,
        /// The files of the command line, as they stand there.
        pub(crate) files: Vec<PathBuf>,
        /// What it gives for the program's own parameters.
        pub(crate) values: Values,
        /// The names of the parameters it has.
        pub(crate) named: Vec<&'static str>,
        registrar: Registrar,
        load: Option<Load>,
    }

    impl Launch {
        pub(super) fn new(
            identity: Identity,
            help: &'static Help,
            reclaim: Option<Arc<dyn Fn() + Send + Sync>>,
            registrar: Registrar,
            load: Option<Load>,
        ) -> Launch {
            Launch {
                identity,
                help,
                reclaim,
                updates: None,
                files: Vec::new(),
                values: Values::default(),
                named: Vec::new(),
                registrar,
                load,
            }
        }

        /// The registrar with what the program's loader brought from `folder`; no folder: the
        /// loader is not called.
        pub(crate) fn into_registrar(mut self, folder: Option<&Path>) -> Registrar {
            if let (Some(load), Some(folder)) = (self.load, folder) {
                load(&mut self.registrar, folder);
            }
            self.registrar
        }
    }
}

/// What a request to View's own source of updates tells about the person, in `language`: its
/// sentence in the question about checking by itself, for `main.rs` alone. A program with a source
/// of its own says its own.
pub fn update_sends(language: &str) -> String {
    let name = [("app", Identity::view().name)];
    let key = TextKey::message("update-sends");
    (own_texts().get(&Language::new(language), &key, &name)).unwrap_or_default()
}

/// View's own texts, for what is said where no session has them.
fn own_texts() -> &'static Texts {
    static TEXTS: std::sync::OnceLock<Texts> = std::sync::OnceLock::new();
    TEXTS.get_or_init(|| {
        let mut texts = Texts::new();
        for (language, table) in [
            (Language::ENGLISH, ENGLISH_TEXTS),
            (Language::RUSSIAN, RUSSIAN_TEXTS),
        ] {
            if let Err(error) = texts.add("view", &language, table) {
                tracing::warn!(%error, "View's own texts are not read");
            }
        }
        texts
    })
}

/// What the command line asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Version,
    Options,
    /// An option the program does not have.
    Unknown,
    /// The window, with the files of the command line.
    Window,
}

/// What the first argument asks for, it alone: options come before the files (POSIX, Utility Syntax
/// Guideline 9, <https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html>). macOS
/// itself passes arguments with one hyphen: `-psn_<n>_<n>` at a first start, `-<Name> <value>` for a
/// user default; there none of them is refused.
fn asked(first: &OsStr, macos: bool) -> Asked {
    let bytes = first.as_encoded_bytes();
    match bytes {
        b"--version" => Asked::Version,
        b"--help" | b"-h" => Asked::Options,
        b"-" | b"--" => Asked::Window,
        _ if bytes.starts_with(b"--") => Asked::Unknown,
        _ if bytes.starts_with(b"-") && !macos => Asked::Unknown,
        _ => Asked::Window,
    }
}

/// Takes the `named` parameters that stand first in the `line`, each with the argument after it; or
/// the parameter given wrong and its fault, never the value. The look passes over what macOS adds at
/// a first start ([`asked`]), and only where a parameter follows is that taken too.
fn values(
    named: &[Parameter],
    line: &mut Vec<OsString>,
    macos: bool,
) -> Result<Values, (&'static str, &'static str)> {
    let before = |first: &OsString| macos && first.as_encoded_bytes().starts_with(b"-psn_");
    let begins = usize::from(line.first().is_some_and(before));
    let mut at = begins;
    let mut values: Vec<(String, String)> = Vec::new();
    while let Some(argument) = line.get(at) {
        let name = argument.to_str().and_then(|text| text.strip_prefix("--"));
        let Some(name) = (named.iter().map(|own| own.name)).find(|own| Some(*own) == name) else {
            break;
        };
        if values.iter().any(|(given, _)| given == name) {
            return Err((name, "is given twice"));
        }
        let value = line.get(at + 1).ok_or((name, "needs a value"))?;
        let value = value.to_str().ok_or((name, "its value is not Unicode"))?;
        if value.len() > VALUE {
            return Err((name, "its value is over 4096 bytes"));
        }
        values.push((name.to_string(), value.to_string()));
        at += 2;
    }
    if at > begins {
        line.drain(..at);
    }
    Ok(Values::new(values))
}

/// The files of a command line that asks for the window: without what macOS adds at a first start
/// ([`asked`]) and without the `--` that ends the options (Guideline 10).
pub(crate) fn files(arguments: impl Iterator<Item = OsString>, macos: bool) -> Vec<PathBuf> {
    let mut arguments = arguments.peekable();
    let _ = arguments.next_if(|first| macos && first.as_encoded_bytes().starts_with(b"-psn_"));
    let _ = arguments.next_if(|first| first == "--");
    arguments.map(PathBuf::from).collect()
}

/// The program's own path.
fn program() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// The text of [`options`] with those of the program's own.
fn with_parameters(text: String, parameters: &[Parameter]) -> String {
    let Some((above, last)) = text.rsplit_once('\n').filter(|_| !parameters.is_empty()) else {
        return text;
    };
    let mut text = above.replacen("[<option>]", "[<option>...]", 1);
    for Parameter { name, value, about } in parameters {
        text += &format!("\n  --{name} {value}\n{:15}{about}", "");
    }
    text + "\n" + last
}

/// What `--help` writes of the program `id`, by the name of its file `program`: a person copies the
/// line.
fn options(program: Option<&Path>, id: &str) -> String {
    let name = program.and_then(Path::file_name);
    let id = name.map_or(id.into(), |name| name.to_string_lossy());
    format!(
        "\
Usage: {id} [<option>] [--] [<file>...]

  -h, --help   Write this text and end.
  --version    Write the version, the build and the engine, and end.
  --draw-scene <scene>... --out <folder> [--language en|ru] [--scale <n>]
               Draw pictures of the help into the folder, and end.
  --           Files follow, also those whose names begin with \"-\"."
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;

    use ifpdf_view_commands::{
        Error, Extension, GuestMaker, Invocation, Language, Platform, Registrar, Session, TextKey,
        WindowRequest,
    };
    use ifpdf_view_extension as wire;

    use ifpdf_view_updates::{Https, Source};

    use super::{
        APP_ID, App, Asked, Build, Identity, Launch, Parameter, RunError, VALUE, about_window,
        asked, files, options, program, update_sends,
    };
    use crate::menu::{Item, System, model};
    use crate::shell::Shell;

    /// A guest that holds nothing but its name.
    struct Named(&'static str);

    impl wire::Guest for Named {
        fn declare(&self) -> wire::Declaration {
            wire::Declaration {
                about: wire::About {
                    id: self.0.to_string(),
                    version: "1.0".to_string(),
                    author: "Acme".to_string(),
                    name: format!("{}-name", self.0),
                    about: format!("{}-about", self.0),
                },
                texts: (["en", "ru"].iter())
                    .map(|language| wire::TextTable {
                        language: language.to_string(),
                        ftl: format!("{0}-name = Name\n{0}-about = About\n", self.0),
                    })
                    .collect(),
                ..Default::default()
            }
        }

        fn handle(
            &mut self,
            _reach: &mut dyn wire::Reach,
            _request: wire::Request,
        ) -> Result<wire::Response, wire::Failure> {
            Ok(wire::Response::Done)
        }
    }

    fn maker(id: &'static str) -> GuestMaker {
        Arc::new(move || Box::new(Named(id)) as Box<dyn wire::Guest>)
    }

    /// A module that brings the extension `acme`.
    struct Module;

    impl Extension for Module {
        fn name(&self) -> &'static str {
            "module"
        }

        fn register(&self, r: &mut Registrar) -> Result<(), Error> {
            r.guest_module(maker("acme"))
        }
    }

    /// the program's loader runs once, for a window alone, after the module's
    /// extensions and before the points are given: not by `--version` or `--draw-scene`, not at
    /// the launch, not where the system names no folder.
    #[test]
    fn the_start() {
        // Each run of a loader: its folder, and whether the module's extension was there.
        let runs = Rc::<RefCell<Vec<(PathBuf, bool)>>>::default();
        let start = |line: &[&str]| -> (Result<Option<Launch>, RunError>, String) {
            let noted = Rc::clone(&runs);
            let load = move |r: &mut Registrar, folder: &Path| {
                let seen = r.extensions().contains(&"acme");
                noted.borrow_mut().push((folder.to_path_buf(), seen));
                (r.guest_loaded(maker("probe")(), maker("probe"), [1; 32])).expect("registers");
            };
            let app = (App::new(Identity::view()).extension(Module)).expect("the module registers");
            let mut out = Vec::new();
            let launch = (app.with_loader(load)).launch(line.iter().map(Into::into), &mut out);
            (launch, String::from_utf8(out).expect("text"))
        };
        let app = App::new(Identity::view());
        let version = about_window::of_the_file(app.identity(), app.registrar().text_tables());
        let (launch, out) = start(&["--version"]);
        assert!(matches!(launch, Ok(None)));
        assert_eq!(out, format!("{version}\n"));
        let source: Arc<dyn Source> =
            Arc::new(Https::new("https://example.org/a", update_sends).expect("an address"));
        for (keys, line) in [
            (&[[1; 32]][..], "updates: public=https://example.org/a\n"),
            (&[][..], ""),
        ] {
            let app = App::new(Identity::view()).updates(source.clone(), "public", keys);
            let mut out = Vec::new();
            (app.launch([OsString::from("--version")].into_iter(), &mut out)).expect("answers");
            assert_eq!(
                String::from_utf8(out).expect("text"),
                format!("{version}\n{line}")
            );
        }
        let (launch, out) = start(&["--draw-scene"]);
        assert!(matches!(launch, Err(RunError::Scene(_))) && out.is_empty());
        let (launch, out) = start(&["--help"]);
        assert!(matches!(launch, Ok(None)));
        assert_eq!(
            out,
            format!("{}\n", options(program().as_deref(), "ifpdf-view"))
        );
        let (launch, out) = start(&["--foo"]);
        let error = launch.err().expect("no such option");
        assert_eq!((error.exit_code(), out.as_str()), (2, ""));
        let words = format!(
            "unknown option --foo\n\n{}",
            options(program().as_deref(), "ifpdf-view")
        );
        assert_eq!(error.to_string(), words);
        for (file, name) in [(Some("bin/View Beta"), "View Beta"), (None, "ifpdf-view")] {
            let options = options(file.map(Path::new), "ifpdf-view");
            assert!(options.starts_with(&format!("Usage: {name} [<option>]")));
        }

        let window = || match start(&["a.pdf"]) {
            (Ok(Some(launch)), out) if out.is_empty() => launch,
            (_, out) => panic!("no launch: {out}"),
        };
        let launch = window();
        let without = window().into_registrar(None);
        assert!(!without.extensions().contains(&"probe"));
        assert_eq!(*runs.borrow(), [], "no loader ran yet");

        let folder = Path::new("some/extensions");
        let registrar = launch.into_registrar(Some(folder));
        assert_eq!(*runs.borrow(), [(folder.to_path_buf(), true)]);
        assert!(registrar.extensions().contains(&"probe"));
        let mut session = Session::new(Arc::new(ifpdf_view_drawing::EngineRender));
        (registrar.give_points(&mut session)).expect("the session takes the points");
    }

    /// a small program built on View. Its command line, menus, About window, suggested
    /// files and the messages asked of its registrar name it, and none of them View.
    #[test]
    fn a_program_has_its_own_name() {
        let app = || {
            let identity = Identity::new("acme-proof", "Acme Proof", "1.2.3");
            App::new(identity).parameter(JOB).expect("a parameter")
        };
        let written = |option: &str| {
            let mut out = Vec::new();
            let launch = app().launch([OsString::from(option)].into_iter(), &mut out);
            assert!(matches!(launch, Ok(None)), "{option}");
            String::from_utf8(out).expect("text")
        };
        let mut named = vec![written("--version")];
        let mut all = vec![written("--help")];

        for (language, messages) in [
            (
                Language::ENGLISH,
                [
                    "command-help-show",
                    "error-keys-form",
                    "error-keys-newer",
                    "error-save-open",
                ],
            ),
            (
                Language::RUSSIAN,
                [
                    "command-help-show",
                    "error-keys-form",
                    "error-keys-newer",
                    "error-save-open",
                ],
            ),
        ] {
            for message in messages {
                let app = app();
                let texts = app.registrar().text_tables();
                named.extend(texts.get(&language, &TextKey::message(message), &[]));
            }
        }
        assert_eq!(named.len(), 9, "a message is away");

        let line = ["--job", "17", "a.pdf"].map(OsString::from);
        let launch = app().launch(line.into_iter(), &mut Vec::new());
        let launch = launch.ok().flatten().expect("a window");
        let identity = launch.identity.clone();
        let registrar = launch.into_registrar(None);
        let about = about_window::About::of_the_run(&identity, None);
        named.push(about_window::plain(&about, registrar.text_tables()));
        let render = Arc::new(ifpdf_view_drawing::EngineRender);
        let mut shell = Shell::new(&identity.name, registrar, render, None, None).expect("starts");
        let window = shell.open_window();
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let mut items = Vec::new();
            for menu in model(&shell, window, platform) {
                all.push(menu.title);
                items.extend(menu.items);
            }
            let mut own = 0;
            while let Some(item) = items.pop() {
                let title = match item {
                    Item::Run { title, .. } | Item::System(System { title, .. }) => title,
                    Item::Submenu { title, items: more } => {
                        items.extend(more);
                        title
                    }
                    Item::Separator => continue,
                };
                own += usize::from(title.contains("Acme Proof"));
                all.push(title);
            }
            assert!(own >= 2, "the help and About: {own} on {platform:?}");
        }
        for id in [
            "app.keys.duplicate",
            "app.keys.export",
            "report.save",
            "log.save",
        ] {
            shell.run(window, Invocation::bare(id));
            shell.settle();
        }
        let files = (shell.take_requests().into_iter()).filter_map(|request| match request {
            WindowRequest::SaveFile { name, .. } => Some(name),
            _ => None,
        });
        let files: Vec<String> = files.collect();
        let kinds = ["keys", "report", "timing"].map(|of| format!("acme-proof-{of}-"));
        assert_eq!(files.len(), 3, "{files:?}");
        for (file, kind) in files.iter().zip(&kinds) {
            assert!(file.starts_with(kind), "{file}");
        }

        for text in &named {
            assert!(text.contains("Acme Proof"), "{text}");
        }
        for text in named.iter().chain(&all).chain(&files) {
            let bare = text.to_lowercase();
            assert!(
                !bare.contains("ifpdf view") && !bare.contains("ifpdf-view-"),
                "{text}"
            );
        }
    }

    /// three values that read well make a build; any one that does not, none.
    #[test]
    fn a_build_is_read_whole_or_not_at_all() {
        let (number, commit) = (Some("2959"), Some("0123456789abcdef"));
        let time = Some("2026-12-07T19:39:45+01:00");
        let build = Build::read(number, commit, time).expect("a build");
        assert_eq!(
            (build.number, build.commit.as_str(), build.time.as_str()),
            (2959, "0123456789abcdef", "2026-12-07T19:39:45+01:00")
        );
        for (number, commit, time) in [
            (None, commit, time),
            (Some(""), commit, time),
            (number, Some(""), time),
            (number, commit, None),
            (number, commit, Some("")),
            (number, commit, Some("2026-13-07T19:39:45+01:00")),
        ] {
            let read = Build::read(number, commit, time);
            assert_eq!(read, None, "{number:?} {commit:?} {time:?}");
        }
    }

    /// the first argument alone is an option, and what macOS adds at a start is none: a copy
    /// just downloaded gets `-psn_…` at its first start and must open its window.
    #[test]
    fn the_first_argument_decides() {
        use Asked::{Options, Unknown, Version, Window};
        let (mac, other) = (&[true][..], &[false][..]);
        let every = &[true, false][..];
        // The line, on macOS or not, what it asks for, the files the window opens.
        type Row<'a> = (&'a [&'a str], &'a [bool], Asked, &'a [&'a str]);
        let table: [Row; 11] = [
            (&[], every, Window, &[]),
            (&["--version", "a.pdf"], every, Version, &[]),
            (
                &["a.pdf", "--version"],
                every,
                Window,
                &["a.pdf", "--version"],
            ),
            (&["-h"], every, Options, &[]),
            (&["--foo"], every, Unknown, &[]),
            (&["a.pdf", "--foo"], every, Window, &["a.pdf", "--foo"]),
            (&["-"], every, Window, &["-"]),
            (&["--", "-x.pdf"], every, Window, &["-x.pdf"]),
            (&["-psn_0_1"], mac, Window, &[]),
            (&["-psn_0_1"], other, Unknown, &[]),
            (
                &["-AppleLanguages", "(ru)"],
                mac,
                Window,
                &["-AppleLanguages", "(ru)"],
            ),
        ];
        for (line, systems, asks, opens) in table {
            for &macos in systems {
                let mut arguments = line.iter().map(OsString::from);
                let first = arguments.next().unwrap_or_default();
                assert_eq!(asked(&first, macos), asks, "{line:?}, macOS {macos}");
                if asks == Window {
                    let opened = files(line.iter().map(OsString::from), macos);
                    let opens: Vec<PathBuf> = opens.iter().map(PathBuf::from).collect();
                    assert_eq!(opened, opens, "{line:?}, macOS {macos}");
                }
            }
        }
    }

    const JOB: Parameter = Parameter {
        name: "job",
        value: "<number>",
        about: "Check the files for this job.",
    };
    const STATION: Parameter = Parameter {
        name: "station",
        value: "<name>",
        about: "The station that asks.",
    };

    /// what a program with parameters takes from its command line: each parameter
    /// with the argument after it, then the line as [`the_first_argument_decides`] has it. A fault
    /// is told without the value.
    #[test]
    fn a_programs_parameters_stand_before_the_files() {
        enum Then<'a> {
            /// The values, the files the window opens.
            Window(&'a [(&'a str, &'a str)], &'a [&'a str]),
            /// Answered without a window.
            Version,
            /// Refused, with these words before the options.
            Refused(&'a str),
        }
        use Then::{Refused, Version, Window};
        let program = || {
            let app = App::new(Identity::new("acme-proof", "Acme Proof", "1.2.3"));
            let app = app.parameter(JOB).and_then(|app| app.parameter(STATION));
            app.expect("the parameters")
        };
        let [most, over] = [VALUE, VALUE + 1].map(|bytes| "7".repeat(bytes));
        let (mac, other) = (&[true][..], &[false][..]);
        let every = &[true, false][..];
        type Row<'a> = (&'a [&'a str], &'a [bool], Then<'a>);
        let table: [Row; 17] = [
            (
                &["--job", "17", "a.pdf"],
                every,
                Window(&[("job", "17")], &["a.pdf"]),
            ),
            (
                &["--station", "press 4", "--job", "17", "--", "-x.pdf"],
                every,
                Window(&[("station", "press 4"), ("job", "17")], &["-x.pdf"]),
            ),
            (
                &["--job", "--version"],
                every,
                Window(&[("job", "--version")], &[]),
            ),
            (
                &["--job", "--", "a.pdf"],
                every,
                Window(&[("job", "--")], &["a.pdf"]),
            ),
            (
                &["--job", "", "a.pdf"],
                every,
                Window(&[("job", "")], &["a.pdf"]),
            ),
            (
                &["a.pdf", "--job", "17"],
                every,
                Window(&[], &["a.pdf", "--job", "17"]),
            ),
            (&["--job", &most], every, Window(&[("job", &most)], &[])),
            (&["--job", "17", "--version"], every, Version),
            (&["--job"], every, Refused("option --job: needs a value")),
            (
                &["--job", "17", "--job", "18"],
                every,
                Refused("option --job: is given twice"),
            ),
            (
                &["--job", &over],
                every,
                Refused("option --job: its value is over 4096 bytes"),
            ),
            (
                &["--job=17", "a.pdf"],
                every,
                Refused("unknown option --job"),
            ),
            (
                &["--job", "18", "--draw-scene=17", "start"],
                every,
                Refused("unknown option --draw-scene"),
            ),
            (
                &["--job", "17", "--draw-scene", "start"],
                every,
                Refused("unknown option --draw-scene"),
            ),
            (
                &["-psn_0_1", "--job", "17", "a.pdf"],
                mac,
                Window(&[("job", "17")], &["a.pdf"]),
            ),
            (&["-psn_0_1", "--foo"], mac, Window(&[], &["--foo"])),
            (
                &["-psn_0_1", "--job", "17"],
                other,
                Refused("unknown option -psn_0_1"),
            ),
        ];
        let refused = |launch: Result<Option<Launch>, RunError>| {
            let Err(error) = launch else {
                panic!("not refused");
            };
            assert_eq!(error.exit_code(), 2);
            let words = error.to_string();
            let (first, options) = words.split_once("\n\n").expect("the options after it");
            assert!(options.contains("--station <name>"), "{options}");
            let told = first.contains("17") || words.contains("777");
            assert!(!told, "a value told");
            first.to_string()
        };
        for (line, systems, then) in table {
            for &macos in systems {
                let mut out = Vec::new();
                let given = line.iter().map(OsString::from);
                let launch = program().launch_on(macos, given, &mut out);
                match then {
                    Window(values, files) => {
                        let launch = launch.ok().flatten().expect("a window");
                        assert!(launch.values.iter().eq(values.iter().copied()));
                        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
                        assert_eq!(launch.files, files, "macOS {macos}");
                    }
                    Version => {
                        assert!(matches!(launch, Ok(None)));
                        let text = String::from_utf8(out).expect("text");
                        assert!(text.starts_with("Acme Proof"), "{text}");
                    }
                    Refused(words) => assert_eq!(refused(launch), words, "macOS {macos}"),
                }
            }
        }

        #[cfg(unix)]
        let broken: OsString = std::os::unix::ffi::OsStringExt::from_vec(b"17\xff".to_vec());
        #[cfg(windows)]
        let broken: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0x31, 0x37, 0xd800]);
        let line = [OsString::from("--job"), broken];
        let launch = program().launch(line.into_iter(), &mut Vec::new());
        assert_eq!(refused(launch), "option --job: its value is not Unicode");
    }

    /// the names a program may give its parameters, and what `--help` writes of them.
    #[test]
    fn a_program_names_its_parameters() {
        let new = || App::new(Identity::new("acme-proof", "Acme Proof", "1.2.3"));
        let named = |name| Parameter { name, ..JOB };
        const LONG: &str = "a2345678901234567890123456789012345678901234567890123456789012345";
        for name in [
            "",
            "Job",
            "4job",
            "-job",
            "--job",
            "job number",
            "job=",
            "\u{444}",
            LONG,
            "help",
            "version",
            "draw-scene",
            "finish-update",
        ] {
            let error = new().parameter(named(name)).err().expect("refused");
            assert_eq!(error.code, "extension.failed", "{name}");
            assert_eq!(error.get("id"), Some("acme-proof"));
            let reason = error.get("reason").expect("a reason");
            assert!(reason.contains(&format!("{name:?}")), "{reason}");
        }
        let app = new().parameter(JOB).expect("one");
        assert!(app.parameter(JOB).is_err(), "named twice");
        const MANY: [&str; 17] = [
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q-2",
        ];
        let mut app = new().parameter(named(&LONG[..64])).expect("64 bytes");
        for name in &MANY[..15] {
            app = app.parameter(named(name)).expect("up to 16");
        }
        assert!(app.parameter(named(MANY[16])).is_err(), "a 17th");

        let app = new().parameter(JOB).and_then(|app| app.parameter(STATION));
        let mut out = Vec::new();
        let help = [OsString::from("--help")].into_iter();
        let launch = app.expect("two").launch(help, &mut out);
        assert!(matches!(launch, Ok(None)));
        let text = String::from_utf8(out).expect("text");
        let own = "
  --job <number>
               Check the files for this job.
  --station <name>
               The station that asks.
  --           Files follow, also those whose names begin with \"-\".
";
        assert!(text.ends_with(own), "{text}");
        assert!(text.contains(" [<option>...] [--] [<file>...]\n"), "{text}");
    }

    /// the version in the bundle's `Info.plist`, kept by hand, is the program's.
    #[test]
    fn the_bundle_has_the_programs_version() {
        let plist = include_str!("../macos/Info.plist");
        let (_, after) = (plist.split_once("<key>CFBundleShortVersionString</key>"))
            .expect("the bundle's version");
        let (_, value) = after.split_once("<string>").expect("its value");
        let (version, _) = value.split_once("</string>").expect("its end");
        assert_eq!(version, env!("CARGO_PKG_VERSION"));
    }

    /// the application ID is one in every release file that names it: the bundle identifier
    /// of the release `Info.plist`, the name of the release desktop entry, the AppStream ID and the
    /// Flatpak manifest's `app-id`. One changed alone, the
    /// window no longer matches its entry, or the system keeps two records of the application.
    /// The AppStream file's first release also carries the program's version.
    #[test]
    fn the_release_files_carry_the_app_id() {
        let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |path: &str| {
            std::fs::read_to_string(crate_dir.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
        };
        let between = |text: &str, after: &str, open: &str, close: &str| -> String {
            let (_, rest) = text
                .split_once(after)
                .unwrap_or_else(|| panic!("no {after}"));
            let (_, rest) = rest.split_once(open).unwrap_or_else(|| panic!("no {open}"));
            let (value, _) = rest
                .split_once(close)
                .unwrap_or_else(|| panic!("no {close}"));
            value.trim().to_string()
        };
        let plist = read("macos/release/Info.plist");
        let bundle = between(
            &plist,
            "<key>CFBundleIdentifier</key>",
            "<string>",
            "</string>",
        );
        assert_eq!(bundle, APP_ID, "the release Info.plist");
        // The release desktop entry: the one entry of `linux/` that is not the development one.
        let mut entries: Vec<String> = std::fs::read_dir(crate_dir.join("linux"))
            .expect("linux/")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.ends_with(".desktop") && !name.ends_with(".development.desktop"))
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            [format!("{APP_ID}.desktop")],
            "the release desktop entry"
        );
        let metainfo = read(&format!("linux/{APP_ID}.metainfo.xml"));
        assert_eq!(
            between(&metainfo, "<component", "<id>", "</id>"),
            APP_ID,
            "AppStream"
        );
        // The first AppStream release, written by hand, carries the program's one version.
        assert_eq!(
            between(&metainfo, "<release ", "version=\"", "\""),
            env!("CARGO_PKG_VERSION"),
            "the first AppStream release"
        );
        // The Flatpak manifest: the one file of `linux/flatpak/`, named after the ID it declares.
        let mut manifests: Vec<String> = std::fs::read_dir(crate_dir.join("linux/flatpak"))
            .expect("linux/flatpak/")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        manifests.sort();
        assert_eq!(manifests, [format!("{APP_ID}.yml")], "the Flatpak manifest");
        let manifest = read(&format!("linux/flatpak/{APP_ID}.yml"));
        assert_eq!(
            manifest
                .lines()
                .find_map(|line| line.strip_prefix("app-id:"))
                .map(str::trim),
            Some(APP_ID),
            "the Flatpak manifest's app-id"
        );
    }

    /// the release files of the three systems name the types View opens, PDF and DXF, both in
    /// each, and offer View without making it the default of either.
    #[test]
    fn the_file_managers_offer_view_for_pdf_and_dxf() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |path: &str| {
            std::fs::read_to_string(crate_dir.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
        };
        let strings = |text: &str| -> Vec<String> {
            let rest = text.split("<string>").skip(1);
            rest.filter_map(|rest| Some(rest.split_once("</string>")?.0.to_string()))
                .collect()
        };

        let plist = read("macos/release/Info.plist");
        let after = |text: &str, key: &str| -> Vec<String> {
            let mark = format!("<key>{key}</key>");
            let rest = text.split(&mark).skip(1);
            rest.map(|rest| rest.trim_start().to_string()).collect()
        };
        let types = |key: &str| -> Vec<Vec<String>> {
            (after(&plist, key).iter())
                .map(|rest| strings(rest.split_once("</array>").expect("a list of types").0))
                .collect()
        };
        assert_eq!(types("LSItemContentTypes"), [["com.adobe.pdf"]]);
        assert_eq!(types("CFBundleTypeExtensions"), [["dxf"]]);
        let ranks = after(&plist, "LSHandlerRank");
        assert_eq!(ranks.len(), 2, "a type without a rank");
        for rank in &ranks {
            assert!(rank.starts_with("<string>Alternate</string>"), "a rank");
        }
        // A type declared for the extension would take it from the programs that declare another.
        assert!(!plist.contains("TypeDeclarations"));

        // What the installer writes for an extension its uninstaller takes away; neither touches the
        // extension's (Default) or the person's choice.
        let installer = read("windows/installer.nsi");
        let code: Vec<&str> = (installer.lines().map(str::trim))
            .filter(|line| !line.starts_with(';'))
            .collect();
        let inserted = |of: &str| -> Vec<Vec<&str>> {
            let calls = (code.iter())
                .filter_map(|line| line.strip_prefix("!insertmacro ")?.strip_prefix(of));
            calls
                .map(|call| call.split('"').skip(1).step_by(2).take(2).collect())
                .collect()
        };
        let written = inserted("OFFER_FOR ");
        let extensions: Vec<&str> = written.iter().map(|call| call[0]).collect();
        assert_eq!(extensions, [".pdf", ".dxf"], "the installer");
        assert_ne!(written[0][1], written[1][1], "one class for two types");
        assert_eq!(inserted("OFFER_NO_MORE_FOR "), written, "the uninstaller");
        for offer in [
            r#"WriteRegNone HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${PROGID}""#,
            r#"WriteRegStr HKCU "${CLASSES}\Applications\ifpdf-view.exe\SupportedTypes" "${EXTENSION}" """#,
            r#"WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" "${EXTENSION}" "${PROGID}""#,
        ] {
            assert!(code.contains(&offer), "not written: {offer}");
        }
        // The key of an extension, by the macro's spelling or by its own, and what stands under it.
        let under_extension = |line: &str| -> Option<String> {
            let key = line.split('"').nth(1)?;
            let class = (key.strip_prefix(r"${CLASSES}\"))
                .or_else(|| key.strip_prefix(r"Software\Classes\"))?;
            let names = ["${EXTENSION}", ".pdf", ".dxf"];
            Some(
                names
                    .iter()
                    .find_map(|name| class.strip_prefix(name))?
                    .to_string(),
            )
        };
        for line in &code {
            let under = under_extension(line);
            if line.starts_with("WriteReg") {
                let default = under.as_deref() == Some("") && line.split('"').nth(3) == Some("");
                assert!(!default && !line.contains("UserChoice"), "{line}");
            }
            if line.starts_with("DeleteRegKey") && under.is_some() {
                assert!(line.contains(" /ifempty "), "others' keys go too: {line}");
            }
        }

        for entry in [APP_ID, "dev.ifpdf.view.development"] {
            let entry = read(&format!("linux/{entry}.desktop"));
            let types = entry
                .lines()
                .find_map(|line| line.strip_prefix("MimeType="));
            assert_eq!(types, Some("application/pdf;image/vnd.dxf;"));
        }
        let metainfo = read(&format!("linux/{APP_ID}.metainfo.xml"));
        let types: Vec<&str> = (metainfo.split("<mediatype>").skip(1))
            .filter_map(|rest| Some(rest.split_once("</mediatype>")?.0))
            .collect();
        assert_eq!(types, ["application/pdf", "image/vnd.dxf"], "AppStream");
    }
}
