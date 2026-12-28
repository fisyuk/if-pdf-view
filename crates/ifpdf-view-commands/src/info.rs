//! The file information's state in the session and the window commands of the boxes, the units
//! and the long lists of Document and Fonts.
//! Each reads, none is offered to the MCP server:
//! they change what is shown, not the document.

use std::sync::Arc;

use ifpdf_view_document::FileInfo;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::Registrar;
use crate::keys::{Chord, Key, Mods};
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::{RunContext, Session, WindowId};
use crate::units::Units;

pub const BOXES: CommandId = CommandId::new("view.boxes");
pub const UNITS: CommandId = CommandId::new("view.units");
pub const MEDIA: CommandId = CommandId::new("view.media");
pub const INFO_WHOLE: CommandId = CommandId::new("view.info.whole");

/// The file information of a document: read on a worker, then its data or why it failed.
#[derive(Clone, Debug, PartialEq)]
pub enum InfoState {
    Reading,
    Ready(Arc<FileInfo>),
    /// `info.read`: the gathering panicked.
    Failed(Error),
}

/// A long list of the file information: Document's three trees and Fonts' blocks, each capped at
/// `TREE_CAP` until it is shown whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InfoList {
    /// The output intents.
    #[default]
    Intents,
    /// The color spaces.
    Spaces,
    /// The profiles of objects.
    Profiles,
    /// The fonts.
    Fonts,
}

impl InfoList {
    pub(crate) fn index(self) -> usize {
        match self {
            InfoList::Intents => 0,
            InfoList::Spaces => 1,
            InfoList::Profiles => 2,
            InfoList::Fonts => 3,
        }
    }

    /// The setting's value: `intents`, `spaces`, `profiles`, `fonts`.
    pub fn name(self) -> &'static str {
        match self {
            InfoList::Intents => "intents",
            InfoList::Spaces => "spaces",
            InfoList::Profiles => "profiles",
            InfoList::Fonts => "fonts",
        }
    }
}

/// The settings of `view.media`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MediaSettings {
    /// Whether the page's whole media box is shown, or its crop box; left out: switch.
    #[serde(default)]
    shown: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BoxesSettings {
    /// Left out: switch.
    #[serde(default)]
    shown: Option<bool>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UnitSettings {
    /// Left out: the next of mm → in → pt → mm.
    #[serde(default)]
    unit: Option<Units>,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WholeSettings {
    list: InfoList,
    /// Left out: switch.
    #[serde(default)]
    whole: Option<bool>,
}

/// A command on the window it runs in, with its menu check.
struct OnView<S> {
    spec: Spec,
    act: fn(&mut Session, WindowId, S),
    check: Option<fn(&Session, WindowId) -> Option<bool>>,
}

impl<S> Command for OnView<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            (self.act)(cx.session(), window, settings);
        }
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        self.check.and_then(|check| check(session, window))
    }
}

/// `view.units`: the application's unit, in every window.
struct SwitchUnits;

impl Command for SwitchUnits {
    type Settings = UnitSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(UNITS)
            .menu(MenuPlace::new(MenuId::View, 6, 2))
            .chord(Chord::new(Mods::PRIMARY, Key::U))
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: UnitSettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        let unit = settings.unit.unwrap_or(session.units().next());
        session.set_units(unit);
        Ok(NoOutput {})
    }
}

/// Registers `view.units`, `view.boxes`, `view.media` and `view.info.whole`: the core's, beside the built-in
/// extension `view.document`, whose sections read them.
///
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(SwitchUnits)?;
    let primary = |key| Chord::new(Mods::PRIMARY, key);
    r.command(OnView::<BoxesSettings> {
        spec: Spec::new(BOXES)
            .menu(MenuPlace::new(MenuId::View, 6, 0))
            .chord(primary(Key::B)),
        act: |s, w, settings| show_boxes(s, w, settings.shown),
        check: Some(|s, w| s.view(w).map(|view| view.boxes_shown())),
    })?;
    r.command(OnView::<MediaSettings> {
        spec: Spec::new(MEDIA).menu(MenuPlace::new(MenuId::View, 6, 1)),
        act: |s, w, settings| crate::session::area::show_media(s, w, settings.shown),
        check: Some(|s, w| s.view(w).map(|view| view.whole_media())),
    })?;
    // A list shown whole in the window, while its document stays (no menu item, no key).
    r.command(OnView::<WholeSettings> {
        spec: Spec::new(INFO_WHOLE),
        act: |s, w, settings| {
            let switch = |whole: &mut bool| *whole = settings.whole.unwrap_or(!*whole);
            s.with_view(w, |view| {
                if let Some(whole) = view.whole.get_mut(settings.list.index()) {
                    switch(whole);
                }
            });
        },
        check: None,
    })
}

/// `view.boxes`'s act: the page boxes shown in the window as `shown` says, or switched where it is
/// left out; the one deed of the command and of a built-in guest's run of it.
///
pub(crate) fn show_boxes(session: &mut Session, window: WindowId, shown: Option<bool>) {
    session.with_view(window, |view| {
        view.boxes_shown = shown.unwrap_or(!view.boxes_shown);
    });
}

/// `view.boxes`'s settings as its schema takes them, `null` as none: `shown`, or none to switch;
/// any other refused.
pub(crate) fn boxes_settings(settings: serde_json::Value) -> Result<Option<bool>, String> {
    let settings = match settings {
        serde_json::Value::Null => serde_json::Value::Object(serde_json::Map::new()),
        given => given,
    };
    let settings: BoxesSettings = serde_json::from_value(settings).map_err(|e| e.to_string())?;
    Ok(settings.shown)
}
