//! What a panel beside the document is declared as: its place, the contexts it shows in, and how it is
//! read.

use crate::Icon;

/// Where a panel stands: a section of the side panel, or a drawer on the left whose button on
/// the strip shows the icon, or a tab of the column (`Session::column`); or in a drawer of View's.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelPlace {
    Side,
    Drawer(Icon),
    /// In the drawer Objects, in place of its list of Structure: a built-in or a module's guest's alone,
    /// one in the program ([`ifpdf_view_extension::PanelPlace::Structure`]).
    Structure,
}

/// What a panel was declared as by its meaning ([`ifpdf_view_extension::PanelPlace`]), which its place
/// does not tell: a list one picks from and one where one works are both drawers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMeaning {
    Source,
    Detail,
    Work,
}


#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelContext {
    /// While this tool is the window's current tool.
    Tool(&'static str),
    /// While the panel's guest answers that it is offered
    /// ([`ifpdf_view_extension::Request::Offered`]).
    Asked,
    /// On a tab Differences and on the tabs of its two files.
    Compared,
    /// Where the document is a drawing of lines an extension makes: it keeps its layers in a section
    /// of their own.
    Drawing,
}

/// What a panel is: its id (the form of a command id), its place and the contexts it shows in
/// (none: every context). Its title is the message `panel-<id, '.' replaced by '-'>`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelSpec {
    pub id: &'static str,
    pub place: PanelPlace,
    pub contexts: Vec<PanelContext>,
    /// The section or the drawer has a full mode beside its short one (`window.section.full`).
    pub full_mode: bool,
    /// A drawer shown only while the setting Show Debug Panel is on;
    /// no effect on a section.
    pub debug_only: bool,
    /// The section's header has a button before its ×, Show in Its Own Window, running this
    /// command.
    pub window: Option<&'static str>,
    /// A drawer the person works in for a while: an arrangement by name it belongs to has the column
    /// (`Session::column`).
    pub work: bool,
    /// The message with the one word its tab has; none, its title.
    pub word: Option<&'static str>,
    /// It is read in a wide column.
    pub wide: bool,
    /// None: declared by its place alone.
    pub meaning: Option<PanelMeaning>,
}

impl PanelSpec {
    /// A section of the side panel, shown in every context.
    pub fn side(id: &'static str) -> PanelSpec {
        PanelSpec {
            id,
            place: PanelPlace::Side,
            contexts: Vec::new(),
            full_mode: false,
            debug_only: false,
            window: None,
            work: false,
            word: None,
            wide: false,
            meaning: None,
        }
    }

    /// A drawer whose strip button shows `icon`, shown in every context.
    pub fn drawer(id: &'static str, icon: Icon) -> PanelSpec {
        PanelSpec {
            id,
            place: PanelPlace::Drawer(icon),
            contexts: Vec::new(),
            full_mode: false,
            debug_only: false,
            window: None,
            work: false,
            word: None,
            wide: false,
            meaning: None,
        }
    }

    /// The section or the drawer has a full mode, switched by `window.section.full`.
    pub fn with_full_mode(mut self) -> PanelSpec {
        self.full_mode = true;
        self
    }

    /// The section's header gains Show in Its Own Window, running `command`.
    ///
    pub fn with_window(mut self, command: &'static str) -> PanelSpec {
        self.window = Some(command);
        self
    }

    /// The drawer is one to work in ([`PanelSpec::work`]).
    pub fn worked_in(mut self) -> PanelSpec {
        self.work = true;
        self
    }

    /// The drawer's tab has the message `word` in place of its title.
    pub fn with_word(mut self, word: &'static str) -> PanelSpec {
        self.word = Some(word);
        self
    }

    /// The drawer is read in a wide column.
    pub fn read_wide(mut self) -> PanelSpec {
        self.wide = true;
        self
    }

    /// The drawer shows only while the setting Show Debug Panel is on.
    pub fn debug_only(mut self) -> PanelSpec {
        self.debug_only = true;
        self
    }

    /// The panel shows in `context` too; repeatable.
    pub fn when(mut self, context: PanelContext) -> PanelSpec {
        self.contexts.push(context);
        self
    }

    /// A section of the side panel.
    pub fn is_side(&self) -> bool {
        self.place == PanelPlace::Side
    }

    /// A drawer, with its button on the strip.
    pub fn is_drawer(&self) -> bool {
        matches!(self.place, PanelPlace::Drawer(_))
    }

    /// It stands in the view Structure of the drawer Objects.
    pub fn in_structure(&self) -> bool {
        self.place == PanelPlace::Structure
    }
}
