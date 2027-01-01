//! View's own extension: the built-in commands of the application, the commands of opening and
//! viewing a document with the hand tool (`viewing`), the commands of the frame (`arrangement`),
//! View's panels (`panels`) and View's text tables. Each built-in
//! command here only asks the Window for something.

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::{Extension, Registrar};
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, NoSettings, Spec};
use crate::session::{AppWindow, RunContext, WindowId, WindowRequest};
use crate::texts::{Language, TextKey, Texts};

/// View's text tables, compiled in, those of `ifpdf-program` among them.
pub const ENGLISH_TEXTS: &str = concat!(
    include_str!("../texts/en.ftl"),
    include_str!("../../ifpdf-program/texts/en.ftl")
);
pub const RUSSIAN_TEXTS: &str = concat!(
    include_str!("../texts/ru.ftl"),
    include_str!("../../ifpdf-program/texts/ru.ftl")
);

/// The ids of the built-in commands.
pub const QUIT: CommandId = CommandId::new("app.quit");
pub const NEW_WINDOW: CommandId = CommandId::new("window.new");
pub const MINIMIZE: CommandId = CommandId::new("window.minimize");
pub const CLOSE_WINDOW: CommandId = CommandId::new("window.close");
/// The window of the system with every document in it; [`CLOSE_WINDOW`] closes the one document.
///
pub const CLOSE_ALL_TABS: CommandId = CommandId::new("window.close.all");
/// The document after this one in its window and the one before it.
pub const TAB_NEXT: CommandId = CommandId::new("window.tab.next");
pub const TAB_PREVIOUS: CommandId = CommandId::new("window.tab.previous");
/// The other of two documents of the window at the same place.
pub const TAB_SWAP: CommandId = CommandId::new("window.tab.swap");
pub const TAB_BLINK: CommandId = CommandId::new("window.tab.blink");
/// The places where two linked files of a window differ, on a tab of their own.
pub const TAB_DIFFERENCES: CommandId = CommandId::new("window.tab.differences");
/// One, two or three documents of the window side by side, and one of them out of its pane.
pub const PANES: CommandId = CommandId::new("window.panes");
pub const PANE_CLOSE: CommandId = CommandId::new("window.pane.close");
/// A document to a window of its own, to another window, to another place in its row.
pub const TAB_MOVE: CommandId = CommandId::new("window.tab.move");
/// An empty tab beside the one shown.
pub const TAB_NEW: CommandId = CommandId::new("window.tab.new");
/// Every document of the window but the one it runs in closes.
pub const TAB_CLOSE_OTHERS: CommandId = CommandId::new("window.tab.close.others");
/// The documents of all windows in one.
pub const MERGE_WINDOWS: CommandId = CommandId::new("window.merge");
/// A document window brought to the front: the rows of the Window menu's open windows.
pub const WINDOW_FRONT: CommandId = CommandId::new("window.front");
/// The document windows side by side, or one above the other: Window › Arrange. In no list
/// and no menu on Linux ([`Session::offers`](crate::Session::offers)).
pub(crate) const ARRANGE_SIDE: CommandId = CommandId::new("window.arrange.side");
pub(crate) const ARRANGE_STACKED: CommandId = CommandId::new("window.arrange.stacked");
pub const ABOUT: CommandId = CommandId::new("help.about");
/// The Help window at a page, or at what the window works with.
pub const HELP_SHOW: CommandId = CommandId::new("help.show");
/// The Help window at What's New, and at Keyboard Shortcuts: the help's generated pages
/// `whats-new` and `keyboard-shortcuts`.
pub const HELP_NEWS: CommandId = CommandId::new("help.news");
pub const HELP_SHORTCUTS: CommandId = CommandId::new("help.shortcuts");
/// The help on the site, at a page or at its start; not offered by a program without a
/// site ([`crate::Session::set_site`]).
pub const HELP_SITE: CommandId = CommandId::new("help.site");
/// The list of the libraries, fonts and data the program is built with, and their licenses; not
/// offered by a program without it ([`crate::Session::set_licenses`]).
pub const HELP_LICENSES: CommandId = CommandId::new("help.licenses");

/// View's own extension; the application registers it first.
pub struct ViewExtension;

impl Extension for ViewExtension {
    fn name(&self) -> &'static str {
        "view"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        ViewWithout(&[]).register(r)
    }
}

/// [`ViewExtension`] without the built-in extensions named, whose ids are then free for a module's
/// own ([`Registrar::guest_module`]). One no guest takes the place of has no row and no switch,
/// and is off for the core ([`crate::Session::extension_on`]). An id no built-in extension has is
/// refused (`command.settings`).
pub struct ViewWithout(pub &'static [&'static str]);

impl Extension for ViewWithout {
    fn name(&self) -> &'static str {
        "view"
    }

    fn register(&self, r: &mut Registrar) -> Result<(), Error> {
        known(self.0, "to leave out")?;
        r.leave_out(self.0);
        r.texts(Language::ENGLISH, ENGLISH_TEXTS)?;
        r.texts(Language::RUSSIAN, RUSSIAN_TEXTS)?;
        r.command(Request {
            spec: Spec::new(QUIT)
                .menu(MenuPlace::new(MenuId::Application, 9, 0))
                .chord(Chord::new(Mods::PRIMARY, Key::Q)),
            request: |_| Ok(WindowRequest::Quit),
        })?;
        r.command(Request {
            spec: Spec::new(MINIMIZE)
                .menu(MenuPlace::new(MenuId::Window, 0, 0))
                .chord(Chord::new(Mods::PRIMARY, Key::M)),
            request: |window| {
                window
                    .map(WindowRequest::Minimize)
                    .ok_or_else(|| Error::new("command.window").arg("id", MINIMIZE.as_str()))
            },
        })?;
        r.command(Request {
            spec: Spec::new(NEW_WINDOW)
                .menu(MenuPlace::new(MenuId::Window, 0, 1))
                .chord(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::N)),
            request: |_| Ok(WindowRequest::NewWindow),
        })?;
        r.command(NewTab)?;
        // Their rows are a submenu, which the Window makes. No MCP tool: a window means nothing
        // to an MCP client.
        r.command(Request {
            spec: Spec::new(ARRANGE_SIDE),
            request: |window| arrange(window, ARRANGE_SIDE, false),
        })?;
        r.command(Request {
            spec: Spec::new(ARRANGE_STACKED),
            request: |window| arrange(window, ARRANGE_STACKED, true),
        })?;
        r.command(Request {
            spec: Spec::new(CLOSE_WINDOW)
                .menu(MenuPlace::new(MenuId::File, 9, 0))
                .chord(Chord::new(Mods::PRIMARY, Key::W)),
            request: |window| {
                window
                    .map(WindowRequest::Close)
                    .ok_or_else(|| Error::new("command.window").arg("id", CLOSE_WINDOW.as_str()))
            },
        })?;
        r.command(Request {
            spec: Spec::new(CLOSE_ALL_TABS)
                .menu(MenuPlace::new(MenuId::File, 9, 1))
                .chord(Chord::new(PRIMARY_SHIFT, Key::W)),
            request: |window| match window {
                Some(window) => Ok(WindowRequest::CloseAll(window)),
                None => Err(no_window(CLOSE_ALL_TABS)),
            },
        })?;
        // No MCP tool among them: a window means nothing to an MCP client.
        r.command(StepTab { back: false })?;
        r.command(StepTab { back: true })?;
        crate::session::swap::register(r)?;
        crate::session::differences::register(r)?;
        crate::session::panes::register(r)?;
        r.command(MoveTab)?;
        r.command(MergeWindows)?;
        r.command(Request {
            spec: Spec::new(TAB_CLOSE_OTHERS),
            request: |window| match window {
                Some(window) => Ok(WindowRequest::CloseOthers(window)),
                None => Err(no_window(TAB_CLOSE_OTHERS)),
            },
        })?;
        r.command(BringToFront)?;
        r.command(Request {
            spec: Spec::new(ABOUT).menu(MenuPlace::new(MenuId::Application, 0, 1)),
            request: |_| Ok(WindowRequest::Show(AppWindow::About)),
        })?;
        r.command(ShowHelp)?;
        r.command(Request {
            spec: Spec::new(HELP_NEWS).menu(MenuPlace::new(MenuId::Help, 0, 1)),
            request: |window| {
                Ok(WindowRequest::Help {
                    window,
                    page: Some("whats-new".into()),
                })
            },
        })?;
        r.command(Request {
            spec: Spec::new(HELP_SHORTCUTS).menu(MenuPlace::new(MenuId::Help, 0, 2)),
            request: |window| {
                Ok(WindowRequest::Help {
                    window,
                    page: Some("keyboard-shortcuts".into()),
                })
            },
        })?;
        r.command(ShowSite)?;
        // Not offered to MCP, since it opens a program.
        r.command(Request {
            spec: Spec::new(HELP_LICENSES).menu(MenuPlace::new(MenuId::Help, 3, 0)),
            request: |window| Ok(WindowRequest::Licenses { window }),
        })?;
        crate::viewing::register(r)?;
        crate::session::smoothing::register(r)?;
        crate::session::modes::register(r)?;
        crate::session::settings::register(r)?;
        crate::session::debug::register(r)?;
        crate::arrangement::register(r)?;
        crate::info::register(r)?;
        crate::inks::register(r)?;
        crate::layers::register(r)?;
        crate::session::object_profiles::register(r)?;
        crate::substrate::register(r)?;
        crate::session::quality::register(r)?;
        // The press's minimum dot, which Highlight Break and Simulate Flexo both read.
        //
        crate::session::curve::register_dot(r)?;
        crate::session::omitted::register(r)?;
        // The built-ins where their tools stood before they became extensions, so the Tools
        // menu and the toolbar keep their order; the Magnifier's tool and the panels of the later
        // rows keep their places by `TOOLS` and `panels::ORDER`.
        for extension in BUILT_IN.iter().filter(|own| !self.0.contains(&own.id)) {
            match extension.register {
                // A guest registers itself, under its declared id.
                Registers::Guest(make, before) => r.guest_built_in(Arc::new(make), before)?,
                Registers::With(own, make, before) => {
                    r.guest_built_in_with(Arc::new(make), before, Box::new(own))?
                }
            }
        }
        crate::problem::register(r)?;
        crate::panels::register(r)
    }
}

/// Refuses the first of `ids` that no built-in extension has (`command.settings`), with what it was
/// named for.
pub(crate) fn known(ids: &[&'static str], named: &str) -> Result<(), Error> {
    let known = |id: &&&str| BUILT_IN.iter().any(|extension| extension.id == **id);
    match ids.iter().find(|id| !known(id)) {
        None => Ok(()),
        Some(id) => Err(Error::new("command.settings")
            .arg("id", crate::session::settings::APP_EXTENSION.as_str())
            .arg("reason", format!("no extension “{id}” {named}"))),
    }
}

/// A built-in extension: a quality control tool, or a pair
/// that is one function, switched on and off as one in Settings › Extensions. Its id is its tool's;
/// its name is the tool's message, what it does the message `extension-<id, '.' as '-'>-about`,
/// its author "ifPDF View".
pub struct BuiltIn {
    pub id: &'static str,
    /// The message of its name.
    pub title: &'static str,
    /// The message of what it does, one line.
    pub about: &'static str,
    register: Registers,
}

/// How a built-in extension registers: as a guest of the interface,
/// made by the function given.
#[derive(Clone, Copy)]
enum Registers {
    /// A guest made by its function, with what reads its settings from its old keys, if it kept
    /// any before it became an extension.
    Guest(
        fn() -> Box<dyn ifpdf_view_extension::Guest>,
        Option<crate::guest::Before>,
    ),
    /// A guest made by its function, beside which View registers its own part under the
    /// guest's id, so the extension's switch off refuses that part too,
    /// with what reads its settings from its old keys, as [`Registers::Guest`].
    With(
        fn(&mut Registrar) -> Result<(), Error>,
        fn() -> Box<dyn ifpdf_view_extension::Guest>,
        Option<crate::guest::Before>,
    ),
}

/// The Tools menu's order of View's own tools, whichever extension registers each: a built-in
/// extension registers after the core, its tool keeps its place ([`Registrar::tool`]).
pub(crate) const TOOLS: [&str; 6] = [
    crate::viewing::HAND,
    crate::viewing::MAGNIFIER,
    crate::session::meter::METER,
    crate::tape::TAPE,
    crate::gauge::GAUGE,
    crate::BARCODE,
];

/// The built-in extensions, registered right after the core of View: the tools in the
/// toolbar's order, then the quality control tools in the palette's (the Barcode tool's place on
/// the toolbar is its own, so the pair stands at its check's), then Simulate Seamless Print, the
/// modes, the Magnifier, the Navigator, the Document and Fonts sections, then the Comments,
/// the DXF drawings and Custom Ink Opacity.
pub const BUILT_IN: [BuiltIn; 17] = [
    BuiltIn {
        id: "view.meter",
        title: "tool-view-meter",
        about: "extension-view-meter-about",
        // Its tool is a guest; the marks, readings and commands stay View's passes.
        register: Registers::With(
            crate::session::meter::register,
            crate::session::meter::guest,
            None,
        ),
    },
    BuiltIn {
        id: "view.tape",
        title: "tool-view-tape",
        about: "extension-view-tape-about",
        register: Registers::Guest(crate::tape::guest, None),
    },
    BuiltIn {
        id: "view.gauge",
        title: "tool-view-gauge",
        about: "extension-view-gauge-about",
        register: Registers::Guest(crate::gauge::guest, Some(crate::gauge::before)),
    },
    BuiltIn {
        id: "view.coverage",
        title: "check-view-coverage",
        about: "extension-view-coverage-about",
        register: Registers::Guest(
            ifpdf_view_marks::coverage,
            Some(crate::session::quality::coverage_before),
        ),
    },
    BuiltIn {
        id: "view.break",
        title: "check-view-break",
        about: "extension-view-break-about",
        register: Registers::Guest(
            ifpdf_view_marks::break_guest,
            Some(crate::session::breaks::break_before),
        ),
    },
    BuiltIn {
        id: "view.barcodes",
        title: "check-view-barcodes",
        about: "extension-view-barcodes-frame-about",
        register: Registers::Guest(
            ifpdf_view_codes::barcodes::guest::guest,
            Some(crate::session::barcodes::before),
        ),
    },
    BuiltIn {
        id: "view.overlap",
        title: "check-view-overlap",
        about: "extension-view-overlap-about",
        register: Registers::Guest(
            ifpdf_view_marks::overlap,
            Some(crate::session::overlaps::overlap_before),
        ),
    },
    BuiltIn {
        id: "view.flexo",
        title: "check-view-flexo",
        about: "extension-view-flexo-about",
        // The way Curve's commands are View's, the press being its data.
        register: Registers::With(
            crate::session::curve::register,
            ifpdf_view_press::flexo,
            Some(crate::session::flexo::before),
        ),
    },
    BuiltIn {
        id: "view.misregistration",
        title: "check-view-misregistration",
        about: "extension-view-misregistration-about",
        // Shift Again is View's, the ways being the document's.
        register: Registers::With(
            crate::session::misregistration::register,
            ifpdf_view_press::misregistration,
            Some(crate::session::misregistration::before),
        ),
    },
    BuiltIn {
        id: "view.seamless",
        title: "command-repeat-on",
        about: "extension-view-seamless-about",
        register: Registers::With(
            crate::session::repeat::register,
            ifpdf_view_seamless::guest,
            None,
        ),
    },
    BuiltIn {
        id: "view.modes",
        title: "command-view-wireframe",
        about: "extension-view-modes-about",
        register: Registers::Guest(
            ifpdf_view_modes::guest,
            Some(crate::session::modes::modes_before),
        ),
    },
    BuiltIn {
        id: "view.magnifier",
        title: "tool-view-magnifier",
        about: "extension-view-magnifier-about",
        register: Registers::Guest(crate::viewing::magnifier, None),
    },
    BuiltIn {
        id: "view.navigator",
        title: "panel-view-navigator",
        about: "extension-view-navigator-about",
        register: Registers::Guest(crate::navigator::guest, None),
    },
    BuiltIn {
        id: "view.document",
        title: "panel-view-document",
        about: "extension-view-document-about",
        register: Registers::Guest(crate::panels::document, None),
    },
    BuiltIn {
        id: "view.comments",
        title: "panel-view-comments",
        about: "extension-view-comments-about",
        register: Registers::Guest(crate::panels::comments, None),
    },
    BuiltIn {
        id: "view.dxf",
        title: "extension-view-dxf",
        about: "extension-view-dxf-about",
        register: Registers::Guest(ifpdf_view_dxf::guest, None),
    },
    BuiltIn {
        id: "view.opacity",
        title: "extension-view-opacity",
        about: "extension-view-opacity-about",
        register: Registers::Guest(ifpdf_view_opacity::guest, None),
    },
];

/// The name a message is told under where no program has given its own.
const VIEW: &str = "ifPDF View";

/// The texts a registrar begins with: no table yet, View's name and the titles of the built-in
/// extensions. What the program or an extension gives later wins.
pub(crate) fn first_texts() -> Texts {
    let mut texts = Texts::new();
    texts.name_program(VIEW);
    for extension in &BUILT_IN {
        texts.name_extension(extension.id, TextKey::message(extension.title));
    }
    texts
}

/// A built-in command: one request to the Window, made from the window it runs in.
/// The settings of `help.show` and `help.site`: the page, or a reference covered by one; left out,
/// `help.show` takes the page of what the window works with and `help.site` the start page.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HelpSettings {
    #[serde(default)]
    pub page: Option<String>,
}

/// `help.show`: F1, and ⇧⌘/ on macOS (Primary+Shift+Slash), shown nowhere. Not offered to MCP,
/// since it opens a window.
struct ShowHelp;

impl Command for ShowHelp {
    type Settings = HelpSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(HELP_SHOW)
            .menu(MenuPlace::new(MenuId::Help, 0, 0))
            .chord(Chord::new(Mods::NONE, Key::F1))
            .also(
                Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Slash),
                serde_json::json!({}),
            )
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: HelpSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        cx.request(WindowRequest::Help {
            window,
            page: settings.page,
        });
        Ok(NoOutput {})
    }
}

/// `help.site`: the system's browser at the help on the site. Not offered to MCP, since
/// it opens the browser.
struct ShowSite;

impl Command for ShowSite {
    type Settings = HelpSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(HELP_SITE).menu(MenuPlace::new(MenuId::Help, 0, 3))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: HelpSettings) -> Result<NoOutput, Error> {
        cx.request(WindowRequest::HelpSite {
            page: settings.page,
        });
        Ok(NoOutput {})
    }
}

/// The settings of `window.front`: the number of the window.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrontSettings {
    pub window: u64,
}

/// `window.front`: a document window comes to the front, out of the minimized state too, and a
/// document behind another one of its window is shown there. In no menu
/// by itself: the Window menu makes a row for each open window.
struct BringToFront;

impl Command for BringToFront {
    type Settings = FrontSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(WINDOW_FRONT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: FrontSettings) -> Result<NoOutput, Error> {
        let window = WindowId(settings.window);
        open(cx, window, WINDOW_FRONT)?;
        cx.session().turn(window);
        cx.request(WindowRequest::Front(window));
        Ok(NoOutput {})
    }
}

const PRIMARY_SHIFT: Mods = Mods::PRIMARY.with(Mods::SHIFT);

fn no_window(id: CommandId) -> Error {
    Error::new("command.window").arg("id", id.as_str())
}

/// Refuses for `id` a document that is not open.
fn open(cx: &mut RunContext<'_>, window: WindowId, id: CommandId) -> Result<(), Error> {
    let open = cx.session().windows().contains(&window);
    open.then_some(()).ok_or_else(|| no_window(id))
}

/// `window.tab.next` and `window.tab.previous`: a turn to the neighbor, from the last to the first.
struct StepTab {
    back: bool,
}

impl Command for StepTab {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        let (id, order, key, shift) = match self.back {
            false => (TAB_NEXT, 0, Key::BracketRight, Mods::NONE),
            true => (TAB_PREVIOUS, 1, Key::BracketLeft, Mods::SHIFT),
        };
        // One key of the keyboard: Ctrl is Control on macOS and Primary elsewhere, and the rows of
        // the shortcuts leave out the one that never arrives.
        let tab = |mods: Mods| Chord::new(mods.with(shift), Key::Tab);
        Spec::new(id)
            .menu(MenuPlace::new(MenuId::Window, 1, order))
            .chord(Chord::new(PRIMARY_SHIFT, key))
            .also(tab(Mods::CONTROL), serde_json::json!({}))
            .also(tab(Mods::PRIMARY), serde_json::json!({}))
            .repeats()
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let id = self.spec().id;
        let window = cx.window().ok_or_else(|| no_window(id))?;
        if let Some(next) = cx.session().next_tab(window, self.back) {
            cx.session().turn(next);
        }
        Ok(NoOutput {})
    }
}

/// `window.tab.new`: an empty tab right of the one shown, or the one the window has already.
struct NewTab;

impl Command for NewTab {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TAB_NEW)
            .menu(MenuPlace::new(MenuId::Window, 0, 2))
            .chord(Chord::new(Mods::PRIMARY, Key::T))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or_else(|| no_window(TAB_NEW))?;
        cx.session().new_tab(window);
        Ok(NoOutput {})
    }
}

/// The settings of `window.tab.move`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveTabSettings {
    /// The document that moves; left out: the one the command runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<u64>,
    /// A document of the window it goes to; left out: a new window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u64>,
    /// The place among the tabs there, from 0; left out: right of the one shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<usize>,
}

/// `window.tab.move`. In no menu by itself: the Window makes its rows, one for each other window.
struct MoveTab;

impl Command for MoveTab {
    type Settings = MoveTabSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TAB_MOVE)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: MoveTabSettings) -> Result<NoOutput, Error> {
        let tab = settings.tab.map(WindowId).or(cx.window());
        let tab = tab.ok_or_else(|| no_window(TAB_MOVE))?;
        let to = settings.to.map(WindowId);
        for window in [Some(tab), to].into_iter().flatten() {
            open(cx, window, TAB_MOVE)?;
        }
        if cx.session().move_tab(tab, to, settings.at) {
            cx.request(WindowRequest::Front(tab));
        }
        Ok(NoOutput {})
    }
}

/// `window.merge`: the documents of all windows, each a tab of this one.
struct MergeWindows;

impl Command for MergeWindows {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(MERGE_WINDOWS).menu(MenuPlace::new(MenuId::Window, 1, 9))
    }

    fn run(&self, cx: &mut RunContext<'_>, _: NoSettings) -> Result<NoOutput, Error> {
        let window = cx.window().ok_or_else(|| no_window(MERGE_WINDOWS))?;
        cx.session().merge_windows(window);
        Ok(NoOutput {})
    }
}

/// What `id`, one of the two of Window › Arrange, asks of the Window.
fn arrange(window: Option<WindowId>, id: CommandId, stacked: bool) -> Result<WindowRequest, Error> {
    match window {
        Some(window) => Ok(WindowRequest::Arrange { window, stacked }),
        None => Err(Error::new("command.window").arg("id", id.as_str())),
    }
}

struct Request {
    spec: Spec,
    request: fn(Option<WindowId>) -> Result<WindowRequest, Error>,
}

impl Command for Request {
    type Settings = NoSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, _settings: NoSettings) -> Result<NoOutput, Error> {
        let request = (self.request)(cx.window())?;
        cx.request(request);
        Ok(NoOutput {})
    }
}
