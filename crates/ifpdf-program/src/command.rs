//! The id of a command, by which its texts and its chords are found, and the declared commands: what
//! a program tells of each but how it runs.

use std::collections::{BTreeSet, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::keys::Chord;
use crate::{Error, Icon};

/// The id of a command: words of `[a-z0-9]` joined by `.`, two or more (`view.zoom.fit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommandId(&'static str);

impl CommandId {
    /// An id; its form is checked when the command registers.
    pub const fn new(id: &'static str) -> CommandId {
        CommandId(id)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// The ids the table of the chords and the settings of every program name.
pub const QUIT: CommandId = CommandId::new("app.quit");
pub const MINIMIZE: CommandId = CommandId::new("window.minimize");
pub const ABOUT: CommandId = CommandId::new("help.about");
/// `app.settings`: the Settings window, Primary+Comma; `menu.rs` places it per platform.
pub const APP_SETTINGS: CommandId = CommandId::new("app.settings");
/// `app.language`: the interface's language.
pub const APP_LANGUAGE: CommandId = CommandId::new("app.language");
/// `log.keep`: the setting "Keep Timing Logs of Files".
pub const LOG_KEEP: CommandId = CommandId::new("log.keep");
pub const TOOL_PICK: CommandId = CommandId::new("tool.pick");
/// `check.pick`: the quality control tool that is on in the window.
pub const CHECK_PICK: CommandId = CommandId::new("check.pick");

/// Which switch of the toolbar a button is of: the extension that has it and the text that
/// names it. Two switches of one wording are two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchOf {
    pub owner: &'static str,
    pub name: &'static str,
}

/// The name has the form of a command id: words of `[a-z0-9]` joined by `.`, two or more.
#[doc(hidden)]
pub fn is_id(name: &str) -> bool {
    let mut words = 0;
    for word in name.split('.') {
        if word.is_empty()
            || !word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return false;
        }
        words += 1;
    }
    words >= 2
}

/// What a command does to the document: `Reads` changes none (opening, zooming, measuring),
/// `Writes` changes one (remarks) and needs the host's right to save. What it does to the view
/// is not an effect.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Reads,
    Writes,
}

/// A menu of the application.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuId {
    Application,
    File,
    Edit,
    View,
    Document,
    Tools,
    Window,
    Help,
}

/// The place of a command in a menu: the menu, the group (separated by lines) and the order in
/// the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuPlace {
    pub menu: MenuId,
    pub group: u16,
    pub order: u16,
}

impl MenuPlace {
    pub const fn new(menu: MenuId, group: u16, order: u16) -> MenuPlace {
        MenuPlace { menu, group, order }
    }
}

/// The place of a tool or a command on the toolbar: the group (separated by a hairline) and the
/// order in the group. Ties keep the order of registration. The two blocks with labels are the
/// groups [`ToolbarPlace::NAVIGATE`] and [`ToolbarPlace::MEASURE`]; a group after them has no label.
/// The units have no place: a list alone puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToolbarPlace {
    pub group: u16,
    pub order: u16,
    /// The first of a run: more room stands before it while the window has it.
    pub apart: bool,
    /// When the button goes from a window too narrow for the whole toolbar: 1 at the step after the
    /// page count, which goes after the labels, 2 at the next; 0 and anything above 2 never. A
    /// command whose button goes has a menu item. A button that never goes, in a row wider than the
    /// window, leaves the row cut at the right edge.
    pub yields: u8,
}

impl ToolbarPlace {
    /// What moves the sheet: the first block.
    pub const NAVIGATE: u16 = 1;
    /// What measures it: the second.
    pub const MEASURE: u16 = 2;

    pub const fn new(group: u16, order: u16) -> ToolbarPlace {
        ToolbarPlace {
            group,
            order,
            apart: false,
            yields: 0,
        }
    }

    pub const fn apart(mut self) -> ToolbarPlace {
        self.apart = true;
        self
    }

    pub const fn yields(mut self, yields: u8) -> ToolbarPlace {
        self.yields = yields;
        self
    }
}

/// What the registry knows of a command; built outside the crate only by [`Spec::new`] and its
/// builder.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub id: CommandId,
    pub effect: Effect,
    /// Offered by the MCP server.
    pub mcp: bool,
    pub menu: Option<MenuPlace>,
    /// The default hot key, the one the menus and the tooltips show.
    pub chord: Option<Chord>,
    /// More default hot keys, each with the settings it runs the command with: bound as
    /// `chord` is, each a row of its own.
    pub also: Vec<(Chord, Value)>,
    /// The place on the toolbar and the button's icon.
    pub toolbar: Option<(ToolbarPlace, Icon)>,
    /// The button shows the command's title in place of its icon while the toolbar has the room.
    pub words: bool,
    /// The button is one of a switch's, exactly one of them pressed at any time. A click on
    /// it asks the command's `on: true`; a switch of one button is not shown.
    pub switch: Option<SwitchOf>,
    /// The button's rank in its switch, by which the switch's buttons stand; 0 with no switch.
    pub rank: u8,
    /// Refused while its window waits for its level, as an extension's says of itself; View's own
    /// are listed by the session.
    refused_waiting: bool,
    /// The text key of the hint of the command's checkbox in a panel.
    hint: Option<&'static str>,
    /// Its held chord runs it again: only what steps does.
    repeats: bool,
    /// Acts on no document: [`Spec::application`].
    application: bool,
    /// Stops what is going on: [`Spec::stops`].
    stops: bool,
    /// Stands in the menu View on macOS: [`Spec::in_view_on_mac`].
    in_view_on_mac: bool,
    /// The command it is listed after: [`Spec::listed_after`].
    listed_after: Option<CommandId>,
    /// Its icon for a person's toolbar: [`Spec::for_toolbar`].
    own_icon: Option<Icon>,
}

impl Spec {
    /// `Reads`, not for MCP, no menu, no chord, not on the toolbar.
    pub fn new(id: CommandId) -> Spec {
        Spec {
            id,
            effect: Effect::Reads,
            mcp: false,
            menu: None,
            chord: None,
            also: Vec::new(),
            toolbar: None,
            words: false,
            switch: None,
            rank: 0,
            refused_waiting: false,
            hint: None,
            repeats: false,
            application: false,
            stops: false,
            in_view_on_mac: false,
            listed_after: None,
            own_icon: None,
        }
    }

    /// The command is the application's, whatever window it runs in, and acts on no document. Where it
    /// asks for a file and its window is closed before the dialog's answer, it runs in the front
    /// window; one without this mark, a document's, does not run then, and the front window says so.
    pub fn application(mut self) -> Spec {
        self.application = true;
        self
    }

    /// The command stops what is going on: its key never changes.
    #[doc(hidden)]
    pub fn stops(mut self) -> Spec {
        self.stops = true;
        self
    }

    /// Whether [`Spec::stops`] was said of it.
    #[doc(hidden)]
    pub fn is_stop(&self) -> bool {
        self.stops
    }

    /// On macOS the command stands at the end of the menu View, by its order.
    #[doc(hidden)]
    pub fn in_view_on_mac(mut self) -> Spec {
        self.in_view_on_mac = true;
        self
    }

    /// Whether [`Spec::in_view_on_mac`] was said of it.
    #[doc(hidden)]
    pub fn is_in_view_on_mac(&self) -> bool {
        self.in_view_on_mac
    }

    /// The command has no menu place of its own and is listed among those of the menu Window, right
    /// after `command`.
    #[doc(hidden)]
    pub fn listed_after(mut self, command: CommandId) -> Spec {
        self.listed_after = Some(command);
        self
    }

    /// What [`Spec::listed_after`] gave.
    #[doc(hidden)]
    pub fn is_listed_after(&self) -> Option<CommandId> {
        self.listed_after
    }

    /// The command has no button and can be put on a person's own toolbar, with this icon.
    /// It gives the command no place on the usual one.
    pub fn for_toolbar(mut self, icon: Icon) -> Spec {
        self.own_icon = Some(icon);
        self
    }

    /// What [`Spec::for_toolbar`] gave.
    #[doc(hidden)]
    pub fn own_icon(&self) -> Option<Icon> {
        self.own_icon
    }

    /// The command steps: a held chord runs it at every repeat.
    #[doc(hidden)]
    pub fn repeats(mut self) -> Spec {
        self.repeats = true;
        self
    }

    /// The hint of the command's checkbox in a panel, by its text key.
    #[doc(hidden)]
    pub fn hint(mut self, hint: &'static str) -> Spec {
        self.hint = Some(hint);
        self
    }

    /// What [`Spec::hint`] gave.
    #[doc(hidden)]
    pub fn hinted(&self) -> Option<&'static str> {
        self.hint
    }

    /// Whether the command is refused while its window waits for its level.
    #[doc(hidden)]
    pub fn refused_waiting(mut self, refused: bool) -> Spec {
        self.refused_waiting = refused;
        self
    }

    /// What [`Spec::refused_waiting`] gave.
    #[doc(hidden)]
    pub fn refuses_waiting(&self) -> bool {
        self.refused_waiting
    }

    pub fn writes(mut self) -> Spec {
        self.effect = Effect::Writes;
        self
    }

    pub fn mcp(mut self) -> Spec {
        self.mcp = true;
        self
    }

    pub fn menu(mut self, place: MenuPlace) -> Spec {
        self.menu = Some(place);
        self
    }

    pub fn chord(mut self, chord: Chord) -> Spec {
        self.chord = Some(chord);
        self
    }

    /// One more hot key, which runs the command with `settings` (an object).
    pub fn also(mut self, chord: Chord, settings: Value) -> Spec {
        self.also.push((chord, settings));
        self
    }

    pub fn toolbar(mut self, place: ToolbarPlace, icon: Icon) -> Spec {
        self.toolbar = Some((place, icon));
        self
    }

    /// The toolbar's button as one of the switch `of`, at `rank` in it: [`Spec::switch`].
    #[doc(hidden)]
    pub fn one_of(mut self, of: SwitchOf, rank: u8) -> Spec {
        self.switch = Some(of);
        self.rank = rank;
        self
    }

    /// Every chord of the command, the shown one first.
    #[doc(hidden)]
    pub fn chords(&self) -> impl Iterator<Item = Chord> + '_ {
        (self.chord.into_iter()).chain(self.also.iter().map(|(chord, _)| *chord))
    }
}

/// The settings of a command that takes none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoSettings {}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

/// The settings a command's schema has by name: a call with any other is refused.
#[doc(hidden)]
pub fn settings_keys(settings: &Value) -> BTreeSet<String> {
    settings
        .get("properties")
        .and_then(Value::as_object)
        .map(|properties| properties.keys().cloned().collect())
        .unwrap_or_default()
}

/// A declared command.
struct Declared {
    spec: Spec,
    source: String,
    settings: Value,
    output: Value,
    /// The names of the settings schema's `properties`.
    keys: BTreeSet<String>,
}

/// The declared commands, in the order they were added: what each is, whose, the schemas of its
/// settings and its output, and the chords taken. How each runs is the registry's that holds it.
#[derive(Default)]
pub struct Catalog {
    declared: Vec<Declared>,
    by_id: HashMap<&'static str, usize>,
    /// The command that declares a chord: what registration refuses by. What a key runs is asked of
    /// the map in effect.
    by_chord: HashMap<Chord, usize>,
}

impl Catalog {
    /// Adds a command by its spec and its schemas as JSON values, and gives its place among them
    /// ([`Catalog::at`]). Refuses an id outside the form, an id or a default chord already taken (by
    /// another command or twice by this one), and settings or output whose schema is not an object,
    /// each naming both sides.
    pub fn declare(
        &mut self,
        source: &str,
        spec: Spec,
        settings: Value,
        output: Value,
    ) -> Result<usize, Error> {
        let id = spec.id.as_str();
        if !is_id(id) {
            return Err(Error::new("command.id").arg("id", id).arg("source", source));
        }
        if let Some(first) = self.command(id) {
            return Err(Error::new("command.taken")
                .arg("id", id)
                .arg("first", &first.source)
                .arg("second", source));
        }
        for (at, chord) in spec.chords().enumerate() {
            let taken = match self.by_chord(chord) {
                Some(taken) => taken.id.as_str(),
                None if spec.chords().take(at).any(|before| before == chord) => id,
                None => continue,
            };
            return Err(Error::new("command.chord")
                .arg("chord", chord)
                .arg("id", id)
                .arg("taken", taken));
        }
        for (which, schema) in [("settings", &settings), ("output", &output)] {
            let kind = schema.get("type").and_then(Value::as_str);
            if kind != Some("object") {
                return Err(Error::new("command.schema")
                    .arg("id", id)
                    .arg("which", which)
                    .arg("type", kind.unwrap_or("none")));
            }
        }
        let keys = settings_keys(&settings);
        let at = self.declared.len();
        self.by_id.insert(id, at);
        for chord in spec.chords() {
            self.by_chord.insert(chord, at);
        }
        self.declared.push(Declared {
            spec,
            source: source.to_string(),
            settings,
            output,
            keys,
        });
        Ok(at)
    }

    fn command(&self, id: &str) -> Option<&Declared> {
        self.at(id).and_then(|at| self.declared.get(at))
    }

    /// The place of the command `id` in the order they were added.
    pub fn at(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// The command `id`.
    pub fn spec(&self, id: &str) -> Option<&Spec> {
        self.command(id).map(|command| &command.spec)
    }

    /// The commands, in the order they were added.
    pub fn specs(&self) -> impl Iterator<Item = &Spec> {
        self.declared.iter().map(|command| &command.spec)
    }

    /// Whether a held chord runs the command `id` again: [`Spec::repeats`].
    pub fn repeats(&self, id: &str) -> bool {
        self.command(id).is_some_and(|command| command.spec.repeats)
    }

    /// Whether the command `id` is the application's: [`Spec::application`].
    pub fn of_application(&self, id: &str) -> bool {
        self.command(id)
            .is_some_and(|command| command.spec.application)
    }

    /// Who added the command `id`: the source it was declared with.
    pub fn source(&self, id: &str) -> Option<&str> {
        self.command(id).map(|command| command.source.as_str())
    }

    pub fn settings_schema(&self, id: &str) -> Option<Value> {
        self.command(id).map(|command| command.settings.clone())
    }

    pub fn output_schema(&self, id: &str) -> Option<Value> {
        self.command(id).map(|command| command.output.clone())
    }

    /// The command one of whose default chords is `chord`.
    pub fn by_chord(&self, chord: Chord) -> Option<&Spec> {
        self.by_chord
            .get(&chord)
            .and_then(|at| self.declared.get(*at))
            .map(|command| &command.spec)
    }

    /// Whether the command `id` has the setting `key`; `None` where nobody declared it.
    pub fn takes(&self, id: &str, key: &str) -> Option<bool> {
        self.command(id).map(|command| command.keys.contains(key))
    }
}
