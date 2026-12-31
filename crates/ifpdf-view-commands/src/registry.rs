//! The registry of commands: everything the application can do, by id, with its
//! settings and output described by JSON Schema and carried as JSON objects.

use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Error;
use crate::jobs::panic_message;
use crate::keys::Chord;
use crate::session::given::Given;
use crate::session::{RunContext, Session, WindowId};

/// The source of a command added by [`Registry::add`] rather than by an extension.
pub const APPLICATION: &str = "application";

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

/// The name has the form of a command id: words of `[a-z0-9]` joined by `.`, two or more.
pub(crate) fn is_id(name: &str) -> bool {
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

/// An icon: SVG path data (the `d` attribute) in a 24 × 24 box, y down, stroked by the Window in
/// the theme's text color. No toolkit type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Icon(pub &'static str);

impl Icon {
    /// No icon: an empty slot.
    pub const NONE: Icon = Icon("");
}

/// The place of a tool or a command on the toolbar: the group (separated by a hairline) and the
/// order in the group. Ties keep the order of registration. The two blocks with labels are the
/// groups [`ToolbarPlace::NAVIGATE`] and [`ToolbarPlace::MEASURE`]; a group after them has no label.
///
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToolbarPlace {
    pub group: u16,
    pub order: u16,
    /// The first of a run: more room stands before it while the window has it.
    pub apart: bool,
    /// When the button goes from a window too narrow for the whole toolbar: 1 at the step after the
    /// page count, which goes after the labels, 2 at the next; 0 and anything above 2 never. A
    /// command whose button goes has a menu item.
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
    /// `chord` is, each a row of its own ([`crate::Shortcuts`]).
    pub also: Vec<(Chord, Value)>,
    /// The place on the toolbar and the button's icon.
    pub toolbar: Option<(ToolbarPlace, Icon)>,
    /// The button is one of a switch's, exactly one of them pressed at any time: the text
    /// that names the switch. A click on it asks the command's `on: true`; a switch of one button
    /// is not shown.
    pub switch: Option<&'static str>,
    /// The button's rank in its switch, by which buttons of one place stand; 0 with no switch.
    pub rank: u8,
    /// Refused while its window waits for its level, as an extension's says of itself; View's own
    /// are listed ([`crate::session::REFUSED_WAITING`]).
    pub(crate) refused_waiting: bool,
    /// The text key of the hint of the command's checkbox in a panel.
    pub(crate) hint: Option<&'static str>,
    /// Its held chord runs it again: only what steps does.
    pub(crate) repeats: bool,
    /// Acts on no document: [`Spec::application`].
    application: bool,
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
            switch: None,
            rank: 0,
            refused_waiting: false,
            hint: None,
            repeats: false,
            application: false,
        }
    }

    /// The command is the application's, whatever window it runs in, and acts on no document. Where it
    /// asks for a file and its window is closed before the dialog's answer, it runs in the front
    /// window; one without this mark, a document's, does not run then, and the front window says so.
    pub fn application(mut self) -> Spec {
        self.application = true;
        self
    }

    /// The command steps: a held chord runs it at every repeat.
    pub(crate) fn repeats(mut self) -> Spec {
        self.repeats = true;
        self
    }

    /// The hint of the command's checkbox in a panel, by its text key.
    pub(crate) fn hint(mut self, hint: &'static str) -> Spec {
        self.hint = Some(hint);
        self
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

    /// The toolbar's button as one of the switch the text `name` names, at `rank` in it:
    /// [`Spec::switch`].
    pub(crate) fn one_of(mut self, name: &'static str, rank: u8) -> Spec {
        self.switch = Some(name);
        self.rank = rank;
        self
    }

    /// Every chord of the command, the shown one first.
    pub(crate) fn chords(&self) -> impl Iterator<Item = Chord> + '_ {
        (self.chord.into_iter()).chain(self.also.iter().map(|(chord, _)| *chord))
    }
}

/// A command: a quick change of the session; long work it starts is a job.
pub trait Command: Send + Sync + 'static {
    type Settings: Serialize + DeserializeOwned + JsonSchema + Default + Send + 'static;
    type Output: Serialize + JsonSchema + Send + 'static;
    fn spec(&self) -> Spec;
    fn run(&self, cx: &mut RunContext<'_>, settings: Self::Settings)
    -> Result<Self::Output, Error>;
    /// The command's check in a window's menu: `Some(true)` checked, `Some(false)` unchecked,
    /// `None` no check.
    fn checked(&self, _session: &Session, _window: WindowId) -> Option<bool> {
        None
    }
}

/// The settings of a command that takes none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoSettings {}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

pub(crate) type Runner =
    Box<dyn Fn(&mut RunContext<'_>, Value) -> Result<Value, Error> + Send + Sync>;
pub(crate) type Checker = Box<dyn Fn(&Session, WindowId) -> Option<bool> + Send + Sync>;

struct Entry {
    spec: Spec,
    source: String,
    settings: Value,
    output: Value,
    /// The names of the settings schema's `properties`.
    keys: BTreeSet<String>,
    run: Runner,
    checked: Checker,
}

/// The registry of commands.
#[derive(Default)]
pub struct Registry {
    entries: Vec<Entry>,
    by_id: HashMap<&'static str, usize>,
    /// The command that declares a chord: what registration refuses by. What a key runs is asked of
    /// the map in effect ([`crate::Shortcuts`]).
    by_chord: HashMap<Chord, usize>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Adds a command of the application ([`APPLICATION`]); refuses an id outside the form, an
    /// id or a default chord already taken (by another command or twice by this one), and settings
    /// or output whose schema is not an object, each naming both sides.
    pub fn add<C: Command>(&mut self, command: C) -> Result<(), Error> {
        self.add_from(APPLICATION, command)
    }

    pub(crate) fn add_from<C: Command>(&mut self, source: &str, command: C) -> Result<(), Error> {
        let spec = command.spec();
        let id = spec.id.as_str();
        let settings = schemars::schema_for!(C::Settings).to_value();
        let output = schemars::schema_for!(C::Output).to_value();
        let command = Arc::new(command);
        let checker = Arc::clone(&command);
        let checked: Checker = Box::new(move |session, window| checker.checked(session, window));
        let run: Runner = Box::new(move |cx, value| {
            let settings: C::Settings = serde_json::from_value(value).map_err(|error| {
                Error::new("command.settings")
                    .arg("id", id)
                    .arg("reason", error)
            })?;
            let output = command.run(cx, settings)?;
            match serde_json::to_value(output) {
                Ok(value) if value.is_object() => Ok(value),
                Ok(_) => Err(Error::new("command.output")
                    .arg("id", id)
                    .arg("reason", "not an object")),
                Err(error) => Err(Error::new("command.output")
                    .arg("id", id)
                    .arg("reason", error)),
            }
        });
        self.add_entry(source, spec, settings, output, run, checked)
    }

    /// Adds a command by its spec, its schemas as JSON values and its runner: the way of a typed
    /// command and of an extension's over the interface, whose
    /// schemas are the declared ones. Refuses as [`Registry::add`] does.
    pub(crate) fn add_entry(
        &mut self,
        source: &str,
        spec: Spec,
        settings: Value,
        output: Value,
        run: Runner,
        checked: Checker,
    ) -> Result<(), Error> {
        let id = spec.id.as_str();
        if !is_id(id) {
            return Err(Error::new("command.id").arg("id", id).arg("source", source));
        }
        if let Some(first) = self.entry(id) {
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
        let keys = settings
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default();
        let at = self.entries.len();
        self.by_id.insert(id, at);
        for chord in spec.chords() {
            self.by_chord.insert(chord, at);
        }
        self.entries.push(Entry {
            spec,
            source: source.to_string(),
            settings,
            output,
            keys,
            run,
            checked,
        });
        Ok(())
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(id).and_then(|&at| self.entries.get(at))
    }

    /// The entry of `id` for a run: a command the program leaves out for a time
    /// ([`crate::Availability::withheld`]) is one nobody registered; a gray one is refused as
    /// such, withheld or not ([`offered`]).
    fn known(&self, cx: &mut RunContext<'_>, id: &str) -> Result<&Entry, Error> {
        (self.entry(id))
            .filter(|_| !cx.session().withheld(id) || cx.session().gray(id))
            .ok_or_else(|| Error::new("command.unknown").arg("id", id))
    }

    /// The commands, in the order they were added.
    pub fn specs(&self) -> impl Iterator<Item = &Spec> {
        self.entries.iter().map(|entry| &entry.spec)
    }

    /// Whether a held chord runs the command `id` again: [`Spec::repeats`].
    pub fn repeats(&self, id: &str) -> bool {
        self.entry(id).is_some_and(|entry| entry.spec.repeats)
    }

    /// Whether the command `id` is the application's: [`Spec::application`].
    pub fn of_application(&self, id: &str) -> bool {
        self.entry(id).is_some_and(|entry| entry.spec.application)
    }

    /// Who added the command `id`: an extension's name or [`APPLICATION`].
    pub fn source(&self, id: &str) -> Option<&str> {
        self.entry(id).map(|entry| entry.source.as_str())
    }

    pub fn settings_schema(&self, id: &str) -> Option<Value> {
        self.entry(id).map(|entry| entry.settings.clone())
    }

    pub fn output_schema(&self, id: &str) -> Option<Value> {
        self.entry(id).map(|entry| entry.output.clone())
    }

    /// The check of the command `id` in `window`'s menu ([`Command::checked`]).
    pub fn checked(&self, id: &str, session: &Session, window: WindowId) -> Option<bool> {
        self.entry(id)
            .and_then(|entry| (entry.checked)(session, window))
    }

    /// The command one of whose default chords is `chord`.
    pub(crate) fn by_chord(&self, chord: Chord) -> Option<&Spec> {
        self.by_chord
            .get(&chord)
            .and_then(|at| self.entries.get(*at))
            .map(|entry| &entry.spec)
    }

    /// Runs the command `id` with JSON settings (an object; `null` is the empty one). A key the
    /// settings schema's `properties` do not name is refused before deserializing, whatever the
    /// settings type says; a panic of the command is `command.panicked`, and the registry stays
    /// usable.
    pub fn run_json(
        &self,
        cx: &mut RunContext<'_>,
        id: &str,
        settings: Value,
    ) -> Result<Value, Error> {
        let entry = self.known(cx, id)?;
        let settings = match settings {
            Value::Null => Value::Object(serde_json::Map::new()),
            Value::Object(map) => {
                if let Some(key) = map.keys().find(|key| !entry.keys.contains(*key)) {
                    return Err(Error::new("command.settings")
                        .arg("id", id)
                        .arg("reason", format!("no setting `{key}`"))
                        .arg("key", key));
                }
                Value::Object(map)
            }
            _ => {
                return Err(Error::new("command.settings")
                    .arg("id", id)
                    .arg("reason", "not an object"));
            }
        };
        offered(cx, id)?;
        preparing(cx, &entry.spec)?;
        let window = cx.window();
        // The timing log's action: begun before the command,
        // its kind read after it.
        let begun = cx.session().action_begin(window, id, &settings);
        let mut result = bordered(entry, cx, settings);
        // A file `file.open` was given whose name goes to a command: its error is this one's.
        if let Some(given) = cx.take_given()
            && result.is_ok()
            && let Err(error) = self.run_given(cx, &given)
        {
            result = Err(error);
        }
        cx.session().action_ran(begun, result.as_ref().map(|_| ()));
        result
    }

    /// Runs the command a given file goes to, in the context's window, with no line of its own in
    /// the timing log; its output is dropped. Refused before it runs for the command's extension,
    /// then for the format's, then while the window waits for its level.
    pub(crate) fn run_given(&self, cx: &mut RunContext<'_>, given: &Given) -> Result<(), Error> {
        let id = given.format.command().unwrap_or_default();
        let entry = self.known(cx, id)?;
        offered(cx, id)?;
        given.format.refusal().map_or(Ok(()), Err)?;
        preparing(cx, &entry.spec)?;
        bordered(entry, cx, given.settings()).map(|_| ())
    }

    /// Whether the command `id` has the setting `path`; `None` where nobody registered it.
    pub(crate) fn takes_path(&self, id: &str) -> Option<bool> {
        self.entry(id).map(|entry| entry.keys.contains("path"))
    }
}

/// Runs an entry; a panic of it is `command.panicked`.
fn bordered(entry: &Entry, cx: &mut RunContext<'_>, settings: Value) -> Result<Value, Error> {
    catch_unwind(AssertUnwindSafe(|| (entry.run)(cx, settings))).unwrap_or_else(|payload| {
        Err(Error::new("command.panicked")
            .arg("id", entry.spec.id.as_str())
            .arg("message", panic_message(payload.as_ref())))
    })
}

/// A gray command refuses first, with no reason, then a switched-off extension's.
///
fn offered(cx: &mut RunContext<'_>, id: &str) -> Result<(), Error> {
    let session = cx.session();
    session.gray_command(id)?;
    if session.offers(id) {
        return Ok(());
    }
    Err(session.off_error(session.owner(id).unwrap_or(id)))
}

/// While the window waits for its level, its layers, inks and the tools' page actions are refused
/// before they run.
fn preparing(cx: &mut RunContext<'_>, spec: &Spec) -> Result<(), Error> {
    let window = cx.window();
    match cx.session().refuses_waiting(window, spec) {
        true => Err(Error::new("view.preparing")),
        false => Ok(()),
    }
}
