//! Wireframe (`view.modes`): a built-in extension on View's interface,
//! a mode of the window, whose command View makes: the outlines
//! of the page's objects alone, on white. This guest holds the mode's setting, Image frames, one for
//! the application, with its command, answers the composite's field `Outlines` from it while the
//! window is in the mode (`Query::Mode`), and gives the mode's line of the options bar.

#![forbid(unsafe_code)]

use ifpdf_view_extension::{
    About, Answer, Chord, CommandDecl, Content, Declaration, Failure, Field, Guest, Icon,
    Invocation, ModeDecl, Mods, Outlines, Query, Reach, Request, Response, Text, Treatment,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The extension's id.
pub const MODES: &str = "view.modes";

/// The mode, by the id of its command.
const WIREFRAME: &str = "view.wireframe";

/// Wireframe's icon: the square and the circle, outlined.
const WIREFRAME_ICON: &str = "M5 5H19V19H5ZM16 12C16 14.2 14.2 16 12 16C9.8 16 8 14.2 8 12C8 9.8 \
     9.8 8 12 8C14.2 8 16 9.8 16 12Z";

const WIREFRAME_IMAGES: &str = "wireframe.images";

/// The extension's settings, its entry of the stored settings: whether the images' frames are
/// outlined, one for the application.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    wireframe_images: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            wireframe_images: true,
        }
    }
}

impl Settings {
    /// The settings an entry holds; absent, `null` or of another form, the defaults.
    fn of(entry: &Value) -> Self {
        Self::deserialize(entry).unwrap_or_default()
    }

    /// The entry that holds them.
    fn entry(self) -> Value {
        json!({ "wireframe_images": self.wireframe_images })
    }
}

/// The settings read from the key View kept before the mode became an extension,
/// once: none while it holds its default.
pub fn before(wireframe_images: bool) -> Option<Value> {
    (!wireframe_images).then(|| Settings { wireframe_images }.entry())
}

/// The settings of `wireframe.images`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImagesSettings {
    pub on: bool,
}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

/// Makes the guest, for its registration.
pub fn guest() -> Box<dyn Guest> {
    Box::new(Modes)
}

/// The guest: it holds nothing; its settings are its stored entry, the mode the window's.
struct Modes;

impl Guest for Modes {
    fn declare(&self) -> Declaration {
        Declaration {
            about: About {
                id: MODES.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "command-view-wireframe".to_string(),
                about: "extension-view-modes-about".to_string(),
            },
            commands: vec![command::<ImagesSettings>(WIREFRAME_IMAGES)],
            treats: vec![Field::Outlines],
            // Primary+Alt+Y.
            modes: vec![ModeDecl {
                id: WIREFRAME.to_string(),
                chord: Some(Chord {
                    mods: Mods {
                        primary: true,
                        alt: true,
                        ..Default::default()
                    },
                    key: "Y".to_string(),
                }),
                icon: Icon(WIREFRAME_ICON.to_string()),
            }],
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        Ok(match request {
            Request::Run {
                command, settings, ..
            } => {
                run(reach, &command, settings)?;
                Response::Output(json!({}))
            }
            Request::Treatment {
                window,
                field: Field::Outlines,
            } => Response::Treatment(outlines(reach, window)?.map(Treatment::Outlines)),
            Request::Treatment { .. } => Response::Treatment(None),
            Request::ModeOptions { .. } => Response::Contents(options(stored(reach)?)),
            _ => Response::Done,
        })
    }
}

/// The mode's line of the options bar: the checkbox Image frames.
fn options(settings: Settings) -> Vec<Content> {
    let on = settings.wireframe_images;
    vec![Content::Toggle {
        label: Text::Key("mode-images".to_string()),
        on,
        run: Invocation {
            id: WIREFRAME_IMAGES.to_string(),
            settings: json!({ "on": !on }),
        },
        enabled: true,
    }]
}

fn command<S: JsonSchema>(id: &str) -> CommandDecl {
    CommandDecl {
        id: id.to_string(),
        settings: schemars::schema_for!(S).to_value(),
        output: schemars::schema_for!(NoOutput).to_value(),
        menu: None,
        chord: None,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

/// Sets the setting and keeps it.
fn run(reach: &mut dyn Reach, command: &str, settings: Value) -> Result<(), Failure> {
    let mut kept = stored(reach)?;
    match command {
        WIREFRAME_IMAGES => kept.wireframe_images = parsed::<ImagesSettings>(command, settings)?.on,
        _ => return Err(failed(&format!("no command `{command}`"))),
    }
    match reach.ask(Query::Save {
        settings: kept.entry(),
    })? {
        Answer::Done => Ok(()),
        _ => Err(failed("an answer out of place to `save`")),
    }
}

/// What the mode asks of a window's composites:
/// nothing of the artwork's color stays, and whether the images' frames are outlined; none out of
/// the mode.
fn outlines(reach: &mut dyn Reach, window: u64) -> Result<Option<Outlines>, Failure> {
    match reach.ask(Query::Mode { window })? {
        Answer::Mode(mode) if mode.as_deref() == Some(WIREFRAME) => {}
        Answer::Mode(_) => return Ok(None),
        _ => return Err(failed("an answer out of place to `mode`")),
    }
    Ok(Some(Outlines {
        artwork: 0,
        images: stored(reach)?.wireframe_images,
    }))
}

/// The extension's settings as kept.
fn stored(reach: &mut dyn Reach) -> Result<Settings, Failure> {
    match reach.ask(Query::Settings)? {
        Answer::Settings(entry) => Ok(Settings::of(&entry)),
        _ => Err(failed("an answer out of place to `settings`")),
    }
}

/// A command's settings, refused as View refuses a command's settings.
fn parsed<S: DeserializeOwned>(id: &str, settings: Value) -> Result<S, Failure> {
    serde_json::from_value(settings).map_err(|error| {
        Failure::new("command.settings")
            .arg("id", id)
            .arg("reason", error)
    })
}

fn failed(reason: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", MODES)
        .arg("reason", reason)
}
