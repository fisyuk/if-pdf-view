//! A program of the family whose window is made of parts: what it is, its extensions, its parameters
//! and its updates.

use std::sync::Arc;

use ifpdf_view_commands::base::Base;
use ifpdf_view_commands::{Edges, Error, Extension, Files, ToolbarList};
use ifpdf_view_updates::Source;

use crate::{App, Identity, Parameter, RunError, program_failed};

/// A program of the family: its identity and its extensions, which bring all it has beside the
/// commands every program has ([`BASE`](ifpdf_view_commands::base::BASE)): Quit, Settings with the
/// language and the keys, the window and its panels, About, the licenses, the report of a problem and
/// the log. It shows no document and has no command of one.
///
/// Commands, menus, keys, buttons of the toolbar, panels, a tab of the settings and texts are of an
/// extension, written by `ifpdf_view_extension` and given to the registrar
/// ([`Registrar::guest_module_with`](crate::Registrar::guest_module_with)). What the program does by
/// itself, between two presses too, is its attendant's ([`Attendant`](crate::Attendant)). An item of a
/// menu, a field of the toolbar or a "?" whose command no one registered is not shown.
pub struct Program {
    app: App,
    /// The window was given.
    windowed: bool,
}

/// The window of a program: of which registered panels its parts are made. The panel in the middle and,
/// at its sides, those an extension declares as a list one picks from
/// ([`PanelPlace::Source`](ifpdf_view_extension::PanelPlace)) and as facts of what is chosen
/// (`PanelPlace::Detail`), which stand there without a word here.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct Window {
    panel: String,
    edges: Edges,
}

impl Window {
    /// The window with the content of `panel` in its middle, a registered one declared as
    /// `PanelPlace::Work` with no window of its own. It is asked by `Request::Window` and answers a
    /// [`WindowContent`](ifpdf_view_extension::WindowContent): `title` is the window's, `above` a row
    /// over the middle, `picture` what stands there, a picture or a canvas, `beside` a column at its
    /// right, alone in the middle where there is no picture, and `status` a line at the bottom. Where the
    /// middle is too narrow for both, as in a small window with both sides open, the column is not shown
    /// beside the picture: nothing may stand in it alone. The panel stands nowhere else, and its attendant
    /// hears [`News::PanelWindow`](crate::News::PanelWindow) as the window opens and as it closes.
    pub fn of(panel: impl Into<String>) -> Window {
        Window {
            panel: panel.into(),
            edges: Edges::default(),
        }
    }

    /// Files brought to the window, dropped on it, given by the system, on the command line or by a
    /// second start, whose names have one of `extensions`, without the dot and in any case of letters,
    /// run `command` once, all that came together: an array of absolute paths under the key `path`, in
    /// the order given, for one file too. That is how the system's dialog for several files gives them,
    /// so one command serves both, and a row of File › Open Recent gives it its one file the same way
    /// ([`Attending::file_opened`](crate::Attending::file_opened) has a file listed). It asks the disk for
    /// nothing, for it runs on the window's thread, which a disk that is away would hold: it keeps the
    /// paths, and a job looks at the files or reads them. The names of the others stand in the status
    /// line. Without this call every file is left out so. A command nobody registered (`command.unknown`) or without `path`
    /// (`extension.failed`) refuses the start.
    pub fn files(mut self, command: impl Into<String>, extensions: &[&str]) -> Window {
        self.edges.files = Some(Files {
            command: command.into(),
            extensions: extensions.iter().map(ToString::to_string).collect(),
        });
        self
    }

    /// The commands of Undo and Redo, first in the Edit menu under their own titles, which do not change
    /// with what is undone, by the keys of every program: Primary+Z and Shift+Primary+Z, on Windows
    /// Ctrl+Y too. While a text field has the focus the two act on its text, else they run the
    /// commands, gray when those are. One with keys or a place in a menu of its own refuses the start
    /// (`extension.failed`): it would be a second Undo.
    pub fn undo(mut self, undo: impl Into<String>, redo: impl Into<String>) -> Window {
        self.edges.undo = Some([undo.into(), redo.into()]);
        self
    }

    /// What `panel` shows stands at the right end of the status line in one row: a label, a mark, a
    /// link, a `Press` or a `Button` of [`Content`](ifpdf_view_extension::Content), alone or in a
    /// `List`; anything else stops the extension. It is asked by `Request::Panel`, and the panel
    /// stands nowhere else. Where the room is short the words at the left, `status` of the
    /// [`WindowContent`](ifpdf_view_extension::WindowContent), are cut first.
    pub fn state(mut self, panel: impl Into<String>) -> Window {
        self.edges.state = Some(panel.into());
        self
    }
}

impl From<Program> for App {
    fn from(program: Program) -> App {
        program.app
    }
}

impl Program {
    /// The program with the commands every program has.
    pub fn new(identity: Identity) -> Program {
        Program {
            app: App::over(identity, &Base),
            windowed: false,
        }
    }

    /// Registers an extension after the ones before it; a refusal stops the start.
    pub fn extension(self, extension: impl Extension) -> Result<Program, Error> {
        let app = self.app.extension(extension)?;
        Ok(Program { app, ..self })
    }

    /// Gives the program its window; a second is refused (`point.taken`). A panel nobody registered, one
    /// with a window of its own and a format an extension declares, whose files would never come, refuse
    /// the start.
    pub fn window(mut self, window: Window) -> Result<Program, Error> {
        self.app.registrar.middle(window.panel)?;
        self.app.registrar.edges(window.edges);
        self.windowed = true;
        Ok(self)
    }

    /// The toolbar as a list: what stands on it, in which order, from the left and from the right edge.
    /// Without it every button stands where its own declaration puts it, and the units are not there. A
    /// second call takes the place of the first.
    ///
    /// ```
    /// use ifpdf_window::{ToolbarList, ToolbarSlot};
    ///
    /// let divider = || ToolbarList::DIVIDER.into();
    /// let list = ToolbarList {
    ///     left: vec![
    ///         "acme.open".into(),
    ///         "acme.save".into(),
    ///         divider(),
    ///         "acme.turn".into(),
    ///     ],
    ///     // A switch, by any of its commands: the last thing at the edge.
    ///     right: vec![ToolbarSlot::fixed("acme.sheet")],
    ///     off: vec!["acme.mirror".to_string()],
    /// };
    /// # assert_eq!(list.right.len(), 1);
    /// ```
    ///
    /// A name is the id of a command or of a tool, one of the fields [`ToolbarList::ZOOM`],
    /// [`ToolbarList::PAGE`] and [`ToolbarList::UNITS`], or a divider. One that is not there, of an
    /// extension switched off or a tool without sense for the file, leaves no hole and no second divider.
    ///
    /// In a narrow window the left side gives way, first as the buttons declare it and then from its end,
    /// while the right side stands. A button at the right has its words while it and all after it take at
    /// most two fifths of the toolbar, else its icon. So what the right sides of two arrangements end with
    /// alike stands at the same spot in both, and the last entry at the edge never goes.
    ///
    /// A person changes the toolbar in Settings. What is [`ToolbarSlot::fixed`] they neither move nor take
    /// off; what stands between it and its edge they take off and put back, each to its place. All else is
    /// theirs, and so is the free room: a space ([`ToolbarList::SPACE`]) is not for a program's list. What a
    /// later version of the list adds comes to the person's too, beside its neighbor in the list.
    ///
    /// What the list does not name is off the toolbar; its menu item and its key stay. Write into `off`
    /// what is left off on purpose, but for the units, which are off unless a list names them. Without
    /// `page` no page number can be typed in the window, for no menu item takes one. The rest is told by
    /// [`Program::toolbar_remarks`], which a test of the program asks for:
    ///
    /// ```ignore
    /// assert_eq!(program.toolbar_remarks(), Vec::<String>::new());
    /// ```
    pub fn toolbar(self, list: ToolbarList) -> Program {
        let app = self.app.toolbar(list);
        Program { app, ..self }
    }

    /// The toolbar while the arrangement of the panels by name `arrangement`, which an extension declares,
    /// is in effect, in place of the usual one ([`Program::toolbar`]). An arrangement without a list of its
    /// own has the usual toolbar.
    pub fn toolbar_in(self, arrangement: &str, list: ToolbarList) -> Program {
        let app = self.app.toolbar_in(arrangement, list);
        Program { app, ..self }
    }

    /// What the lists lose or name in vain, a sentence for each, once every extension has registered;
    /// empty when all is in order ([`Registrar::toolbar_remarks`](crate::Registrar::toolbar_remarks)).
    /// The start writes them to the log and is refused by none.
    pub fn toolbar_remarks(&self) -> Vec<String> {
        self.app.registrar().toolbar_remarks()
    }

    /// Opens the window and runs until the windowing system ends. With `--version`, `--help` or `-h`
    /// first on the command line it writes that and returns; another option first, but the program's own
    /// parameters, is an error ([`RunError::exit_code`]). A start that failed, or graphics lost for
    /// good, is told on the screen too, where nobody reads the standard error.
    pub fn run(mut self) -> Result<(), RunError> {
        if !self.windowed && self.app.refused.is_none() {
            let reason = "`Program::window` was not called".to_string();
            self.app.refused = Some(program_failed(&self.app.identity, reason));
        }
        self.app.run()
    }

    /// Gives the program a parameter of its own, `--<name> <value>` before the files. What a start
    /// gave is told to every attendant by [`Attendant::started`](crate::Attendant::started). Refused:
    /// a name of another form than [`Parameter::name`] says, one named before, an option every program
    /// has, and a 17th parameter. A value is foreign text and no secret: on Linux every user of the
    /// machine can read a command line.
    pub fn parameter(self, parameter: Parameter) -> Result<Program, Error> {
        let app = self.app.parameter(parameter)?;
        Ok(Program { app, ..self })
    }

    /// Where the program's updates come from: the source, the row of builds it moves with, of
    /// `[a-z0-9-]`, and the public halves of the keys it trusts. The signed text of an update must name
    /// [`Identity::id`] as its product and this very channel. Without a call, or with no key, it looks
    /// for none and shows nothing of them.
    pub fn updates(
        self,
        source: Arc<dyn Source>,
        channel: &'static str,
        keys: &'static [[u8; 32]],
    ) -> Program {
        let app = self.app.updates(source, channel, keys);
        Program { app, ..self }
    }

    /// Gives the program's allocator a word when much was freed: `collect` is called on the threads
    /// that freed it ([`mimalloc_collect`](crate::mimalloc_collect)).
    pub fn with_reclaim(self, collect: Arc<dyn Fn() + Send + Sync>) -> Program {
        let app = self.app.with_reclaim(collect);
        Program { app, ..self }
    }

    pub fn identity(&self) -> &Identity {
        self.app.identity()
    }
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
