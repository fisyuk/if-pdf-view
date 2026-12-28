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
use crate::texts::Language;

/// View's text tables, compiled in.
pub const ENGLISH_TEXTS: &str = include_str!("../texts/en.ftl");
pub const RUSSIAN_TEXTS: &str = include_str!("../texts/ru.ftl");

/// The ids of the built-in commands.
pub const QUIT: CommandId = CommandId::new("app.quit");
pub const NEW_WINDOW: CommandId = CommandId::new("window.new");
pub const MINIMIZE: CommandId = CommandId::new("window.minimize");
pub const CLOSE_WINDOW: CommandId = CommandId::new("window.close");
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
/// modes, the Magnifier, the Navigator, the Document and Fonts sections, then the Comments
/// and the DXF drawings.
pub const BUILT_IN: [BuiltIn; 16] = [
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
];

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

/// `window.front`: a document window comes to the front, out of the minimized state too. In no menu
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
        if !cx.session().windows().contains(&window) {
            return Err(Error::new("command.window").arg("id", WINDOW_FRONT.as_str()));
        }
        cx.request(WindowRequest::Front(window));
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
