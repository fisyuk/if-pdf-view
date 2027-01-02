//! The registry of commands: everything the application can do, by id, with its
//! settings and output described by JSON Schema and carried as JSON objects.

use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::Error;
use crate::jobs::panic_message;
use crate::session::given::Given;
use crate::session::{RunContext, Session, WindowId};

/// The source of a command added by [`Registry::add`] rather than by an extension.
pub const APPLICATION: &str = "application";

pub use ifpdf_program::{
    Catalog, CommandId, Effect, Icon, MenuId, MenuPlace, NoOutput, NoSettings, Spec, SwitchOf,
    ToolbarPlace,
};
pub(crate) use ifpdf_program::{is_id, settings_keys};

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

pub(crate) type Runner =
    Box<dyn Fn(&mut RunContext<'_>, Value) -> Result<Value, Error> + Send + Sync>;
pub(crate) type Checker = Box<dyn Fn(&Session, WindowId) -> Option<bool> + Send + Sync>;

/// How a declared command runs and is checked.
struct Runs {
    run: Runner,
    checked: Checker,
}

/// The registry of commands: the [`Catalog`] and how each of them runs.
#[derive(Default)]
pub struct Registry {
    catalog: Catalog,
    /// How each command runs, by its place in the catalog.
    runs: Vec<Runs>,
}

/// What a registry knows of its commands but their running is the catalog's.
impl Deref for Registry {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        &self.catalog
    }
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
        self.catalog.declare(source, spec, settings, output)?;
        self.runs.push(Runs { run, checked });
        Ok(())
    }

    /// The command `id` for a run: a command the program leaves out for a time
    /// ([`crate::Availability::withheld`]) is one nobody registered; a gray one is refused as
    /// such, withheld or not ([`offered`]).
    fn known(&self, cx: &mut RunContext<'_>, id: &str) -> Result<(&Spec, &Runs), Error> {
        (self.catalog.at(id))
            .filter(|_| !cx.session().withheld(id) || cx.session().gray(id))
            .and_then(|at| Some((self.catalog.spec(id)?, self.runs.get(at)?)))
            .ok_or_else(|| Error::new("command.unknown").arg("id", id))
    }

    /// The check of the command `id` in `window`'s menu ([`Command::checked`]).
    pub fn checked(&self, id: &str, session: &Session, window: WindowId) -> Option<bool> {
        (self.catalog.at(id))
            .and_then(|at| self.runs.get(at))
            .and_then(|runs| (runs.checked)(session, window))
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
        let (spec, runs) = self.known(cx, id)?;
        let settings = match settings {
            Value::Null => Value::Object(serde_json::Map::new()),
            Value::Object(map) => {
                if let Some(key) = map
                    .keys()
                    .find(|key| !self.takes(id, key).unwrap_or_default())
                {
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
        preparing(cx, spec)?;
        let window = cx.window();
        // The timing log's action: begun before the command,
        // its kind read after it.
        let begun = cx.session().action_begin(window, id, &settings);
        let mut result = bordered(spec, runs, cx, settings);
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
        let (spec, runs) = self.known(cx, id)?;
        offered(cx, id)?;
        given.format.refusal().map_or(Ok(()), Err)?;
        preparing(cx, spec)?;
        bordered(spec, runs, cx, given.settings()).map(|_| ())
    }

    /// Whether the command `id` has the setting `path`; `None` where nobody registered it.
    pub(crate) fn takes_path(&self, id: &str) -> Option<bool> {
        self.takes(id, "path")
    }
}

/// Runs a command; a panic of it is `command.panicked`.
fn bordered(
    spec: &Spec,
    runs: &Runs,
    cx: &mut RunContext<'_>,
    settings: Value,
) -> Result<Value, Error> {
    catch_unwind(AssertUnwindSafe(|| (runs.run)(cx, settings))).unwrap_or_else(|payload| {
        Err(Error::new("command.panicked")
            .arg("id", spec.id.as_str())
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
