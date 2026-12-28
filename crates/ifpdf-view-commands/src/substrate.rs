//! The substrate of a window's view and its commands: what
//! the inks are printed on, a kind and a color in the display's sRGB kept as entered (RGB, or
//! Lab D50 with its sRGB by the render's `from_lab`). Per window, reset by every opening, kept
//! across pages and sides, never written. Every command reads (nothing in the document changes),
//! none is offered to the MCP server; on a window with no document each changes nothing and
//! returns `Ok`.

use ifpdf_view_drawing::{SUBSTRATE_WHITE, Substrate, SubstrateKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::extension::Registrar;
use crate::inks::{DisplayColor, one_decimal};
use crate::registry::{Command, CommandId, NoOutput, Spec};
use crate::session::{RunContext, WindowId};

pub const SUBSTRATE_KIND: CommandId = CommandId::new("substrate.kind");
pub const SUBSTRATE_COLOR_RGB: CommandId = CommandId::new("substrate.color.rgb");
pub const SUBSTRATE_COLOR_LAB: CommandId = CommandId::new("substrate.color.lab");
pub const SUBSTRATE_RESET: CommandId = CommandId::new("substrate.reset");

/// A view's substrate: its kind and its color as entered, for clear film its tint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSubstrate {
    pub kind: SubstrateKind,
    pub color: DisplayColor,
}

impl Default for ViewSubstrate {
    /// White paper.
    fn default() -> ViewSubstrate {
        ViewSubstrate::of(SubstrateKind::Paper)
    }
}

impl ViewSubstrate {
    /// A kind with its default color.
    pub fn of(kind: SubstrateKind) -> ViewSubstrate {
        ViewSubstrate {
            kind,
            color: DisplayColor::Rgb(kind.default_color()),
        }
    }

    /// The substrate the composite is laid on.
    pub fn drawn(&self) -> Substrate {
        Substrate {
            kind: self.kind,
            color: self.color.rgb(),
        }
    }

    /// Whether it is not white paper: the kind compared, and the color by its RGB.
    pub fn changed(&self) -> bool {
        self.kind != SubstrateKind::Paper || self.color.rgb() != SUBSTRATE_WHITE
    }
}

/// A kind as `substrate.kind` takes it.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum KindSetting {
    #[default]
    Paper,
    Clear,
    Metallized,
}

impl From<KindSetting> for SubstrateKind {
    fn from(kind: KindSetting) -> SubstrateKind {
        match kind {
            KindSetting::Paper => SubstrateKind::Paper,
            KindSetting::Clear => SubstrateKind::Clear,
            KindSetting::Metallized => SubstrateKind::Metallized,
        }
    }
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KindSettings {
    kind: KindSetting,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RgbSettings {
    r: u8,
    g: u8,
    b: u8,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LabSettings {
    /// 0–100, one decimal.
    l: f32,
    /// −128–127, one decimal.
    a: f32,
    /// −128–127, one decimal.
    b: f32,
}

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoSettings {}

/// What a substrate command makes of the window's substrate.
type Act<S> = fn(&mut RunContext<'_>, WindowId, ViewSubstrate, S) -> Result<ViewSubstrate, Error>;

/// A substrate command on the window it runs in.
struct OnSubstrate<S> {
    spec: Spec,
    act: Act<S>,
}

impl<S> Command for OnSubstrate<S>
where
    S: Serialize + serde::de::DeserializeOwned + JsonSchema + Default + Send + Sync + 'static,
{
    type Settings = S;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        self.spec.clone()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: S) -> Result<NoOutput, Error> {
        let Some(window) = cx.window() else {
            return Ok(NoOutput {});
        };
        let Some(substrate) = cx.session().substrate_of(window) else {
            return Ok(NoOutput {});
        };
        let substrate = (self.act)(cx, window, substrate, settings)?;
        cx.session().set_substrate(window, substrate);
        Ok(NoOutput {})
    }
}

/// Registers the four substrate commands.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(OnSubstrate::<KindSettings> {
        spec: Spec::new(SUBSTRATE_KIND),
        act: |_, _, substrate, s| {
            let kind = SubstrateKind::from(s.kind);
            Ok(if kind == substrate.kind {
                substrate
            } else {
                ViewSubstrate::of(kind)
            })
        },
    })?;
    r.command(OnSubstrate::<RgbSettings> {
        spec: Spec::new(SUBSTRATE_COLOR_RGB),
        act: |_, _, substrate, s| {
            Ok(ViewSubstrate {
                color: DisplayColor::Rgb([s.r, s.g, s.b]),
                ..substrate
            })
        },
    })?;
    r.command(OnSubstrate::<LabSettings> {
        spec: Spec::new(SUBSTRATE_COLOR_LAB),
        act: |cx, window, substrate, s| {
            let outside = |value: f32, low: f32, high: f32| !(low..=high).contains(&value);
            if outside(s.l, 0.0, 100.0)
                || outside(s.a, -128.0, 127.0)
                || outside(s.b, -128.0, 127.0)
            {
                return Err(Error::new("command.settings")
                    .arg("id", SUBSTRATE_COLOR_LAB.as_str())
                    .arg("reason", "l is 0–100, a and b −128–127"));
            }
            let lab = [s.l, s.a, s.b].map(one_decimal);
            let color = cx
                .session()
                .from_lab(window, lab)
                .ok_or_else(|| Error::new("substrate.lab.refused"))?;
            Ok(ViewSubstrate {
                color: DisplayColor::Lab { lab, color },
                ..substrate
            })
        },
    })?;
    r.command(OnSubstrate::<NoSettings> {
        spec: Spec::new(SUBSTRATE_RESET),
        act: |_, _, _, _| Ok(ViewSubstrate::default()),
    })
}
