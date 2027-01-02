//! Simulate Misregistration: the quality control tool that shows the
//! page as it prints when the inks do not meet. The tool is a guest of the interface:
//! it keeps
//! the distance and answers `Treatment::Shift`. What stays here is View's: the ways come from the
//! document, a number kept with it and the ink's name (`ifpdf_view_qc::Apart`); Shift Again
//! (`misregistration.again`) takes the next number. `Session::sync_over` shifts the window's
//! composites by the guest's part while it is the window's tool. No plate is drawn for a shift but
//! where the tiles held do not reach far enough (`View::reads`).

use ifpdf_view_qc::{APART, Apart};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::breaks::printing_inks;
use super::quality;
use super::{RunContext, Session, WindowId};
use crate::arrangement::Arrangement;
use crate::registry::{Command, CommandId, NoOutput, Spec};
use crate::view::{Shift, View};
use crate::{Error, Registrar};

/// The tool Simulate Misregistration: the inks shifted, as when they do not meet on the press.
pub const MISREGISTRATION: &str = "view.misregistration";
/// `misregistration.apart`, the guest's: the greatest distance between any two inks.
pub const MISREGISTRATION_APART: CommandId = CommandId::new("misregistration.apart");
/// `misregistration.again`: the inks in new directions, or in those of a number.
pub const MISREGISTRATION_AGAIN: CommandId = CommandId::new("misregistration.again");

/// The distance until one is set, in micrometers.
const DEFAULT: u32 = 200;

/// The shift of a view's shown printing inks in the try `apart`.
pub(crate) fn shift(view: &View, apart: Apart) -> Shift {
    Shift {
        apart,
        inks: printing_inks(view),
    }
}

/// The settings of Simulate Misregistration read from the key it kept before it became an
/// extension: the distance, where it is not the default.
/// Its form is the guest's (`ifpdf-view-press`): `{ "microns": … }`.
pub(crate) fn before(a: &Arrangement) -> Option<Value> {
    (a.misregistration != DEFAULT).then(|| json!({ "microns": a.misregistration }))
}

impl Session {
    /// The greatest distance between any two inks in micrometers, one for the application, as
    /// Simulate Misregistration keeps it in its settings (the guest's form, [`before`]); out of
    /// 0 to 10 mm or not kept, the default.
    pub fn misregistration(&self) -> u32 {
        let kept = (self.start.extension_settings.get(MISREGISTRATION))
            .and_then(|settings| settings.get("microns"))
            .and_then(Value::as_u64);
        match kept {
            Some(microns) if microns <= u64::from(APART[1]) => microns as u32,
            _ => DEFAULT,
        }
    }

    /// The try of a window's document: the distance, and the number its ways are drawn from; none
    /// without a document.
    pub fn apart(&self, window: WindowId) -> Option<Apart> {
        self.apart_by(window, self.misregistration())
    }

    /// The try of a window's document at a distance of `microns`: the ways drawn from the
    /// document's file, so that one made anew keeps them; none without a
    /// document.
    pub(crate) fn apart_by(&self, window: WindowId, microns: u32) -> Option<Apart> {
        let open = self.documents.get(&self.views.get(&window)?.document?)?;
        Some(Apart {
            microns,
            document: open.document.file_hash(),
            seed: open.seed,
            tilt: self.views.get(&window)?.tilt(),
        })
    }

    /// The micrometers of the shift the window's image carries over its whole visible region,
    /// whatever distance is asked now (an extension's status, `Query::Ways`); none while it carries
    /// none.
    pub(crate) fn shown_microns(&self, window: WindowId) -> Option<u32> {
        self.shown_apart(window).map(|apart| apart.microns)
    }

    /// The try of the shift the window's image carries over its whole visible region: its
    /// distance and the ways it was drawn by (`Query::Ways`' `present`); none while it carries
    /// none.
    pub(crate) fn shown_apart(&self, window: WindowId) -> Option<Apart> {
        let view = self.views.get(&window)?;
        let shift = view.shown_treatment.as_deref()?.shift.as_ref()?;
        self.shows_visible(view).then_some(shift.apart)
    }

    /// `misregistration.again`: the next ways of the window's document, after the last number the
    /// first, or those of `seed`; in every window that shows it.
    fn shift_again(&mut self, window: WindowId, seed: Option<u32>) {
        let document = self.views.get(&window).and_then(|view| view.document);
        let Some(open) = document.and_then(|id| self.documents.get_mut(&id)) else {
            return;
        };
        open.seed = seed.unwrap_or(open.seed.wrapping_add(1));
        for window in self.windows.clone() {
            self.sync_over(window);
        }
    }
}

/// The settings of `misregistration.again`: the number of the try; left out, the next one.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgainSettings {
    #[serde(default)]
    pub seed: Option<u32>,
}

struct Again;

impl Command for Again {
    type Settings = AgainSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(MISREGISTRATION_AGAIN)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: AgainSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            cx.session().shift_again(window, settings.seed);
        }
        quality::done(cx, "misregistration.");
        Ok(NoOutput {})
    }
}

/// Registers Shift Again, View's: the ways are the document's, so the core keeps them; the tool,
/// its distance and its section are the guest's (`view.misregistration`).
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Again)
}
