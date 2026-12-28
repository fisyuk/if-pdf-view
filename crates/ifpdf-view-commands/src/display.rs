//! A display's size: the Window describes the display a window
//! is on, and its logical pixels per inch come from a width kept by a ruler, else the system's
//! size where it is not nonsense, else [`ASSUMED`].

use std::ops::RangeInclusive;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::Error;
use crate::extension::Text;
use crate::registry::{Command, CommandId, NoOutput, Spec};
use crate::session::RunContext;
use crate::session::Session;
use crate::texts::TextKey;
use crate::units::Units;

/// `app.display.size`: a display's width by the length a ruler shows on a drawn line.
///
pub const APP_DISPLAY_SIZE: CommandId = CommandId::new("app.display.size");

/// `app.display.profile`: whether colors go through the profiles of the displays.
///
pub const APP_DISPLAY_PROFILE: CommandId = CommandId::new("app.display.profile");

/// A display as the Window reads it from the system; View never asks the system itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Display {
    /// The display's own name (its model), else the system's: with `reported`, the key of a width
    /// kept by a ruler.
    pub name: String,
    /// Its width and height in logical pixels, in the axes of `reported`.
    pub logical: [f64; 2],
    /// Its width and height in millimeters as the system reports them; none where it gives none.
    #[serde(default)]
    pub reported: Option<[f64; 2]>,
    /// The maker's and the model's numbers, on macOS alone, whose name for a display is in the
    /// system's language; none where the system knows them not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<[u32; 2]>,
}

/// Who turns the preview's sRGB into a display's own values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Converts {
    /// The system; `hdr` where the display is in HDR mode.
    System { hdr: bool },
    /// Nobody: View is to.
    Nobody,
    /// The system does not say: shown as sRGB, for a conversion made twice is worse than none.
    Unknown,
}

/// How the colors of a display are seen, as the status line tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayColor {
    pub converts: Converts,
    /// The display's profile; none where there is none or the system does not name it.
    pub profile: Option<DisplayProfile>,
    /// View converts by the profile, or it changes nothing anyone could see; the person's choice
    /// ([`APP_DISPLAY_PROFILE`]) is not in it.
    pub applied: bool,
    /// The display's name where the system does not tell on which of several displays a window
    /// stands: the whole window has the colors of this one.
    pub among: Option<String>,
    /// The other displays under the window, where each part of it has the colors of its own.
    pub beside: Vec<DisplayColor>,
}

/// A display's profile, as the status line tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayProfile {
    pub name: String,
    /// Nobody chose or measured it: the system or the display made it.
    pub made: bool,
}

/// The status line's words on by which profile the colors of a window are seen.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorStatus {
    pub key: &'static str,
    pub args: Vec<(&'static str, Text)>,
    /// In yellow: the colors are not those the page has.
    pub yellow: bool,
}

impl DisplayColor {


    pub(crate) fn status(&self, on: bool) -> ColorStatus {
        let name = |profile: &DisplayProfile| {
            let name = match profile.made {
                true => Text::Key(TextKey::message("status-color-own")),
                false => Text::Plain(profile.name.clone()),
            };
            ("name", name)
        };
        let plain = |name, text: &str| (name, Text::Plain(text.to_string()));
        let (key, args, yellow) = match (self.converts, &self.profile) {
            (Converts::System { hdr: true }, _) => ("status-color-hdr", vec![], true),
            (Converts::Unknown, _) => ("status-color-unknown", vec![], true),
            (Converts::Nobody, None) => ("status-color-none", vec![], true),
            (Converts::Nobody, Some(profile)) if !(on && self.applied) => {
                ("status-color-unused", vec![name(profile)], true)
            }
            (Converts::System { .. }, None) => ("status-color-system", vec![], false),
            (Converts::Nobody, Some(profile)) if self.among.is_some() => {
                let among = self.among.as_deref().unwrap_or_default();
                let args = vec![name(profile), plain("display", among)];
                ("status-color-shared", args, false)
            }
            (Converts::Nobody, Some(profile)) if !self.beside.is_empty() => {
                let more = plain("more", &self.beside.len().to_string());
                ("status-color-several", vec![name(profile), more], false)
            }
            (_, Some(profile)) if profile.made => ("status-color-made", vec![], false),
            (_, Some(profile)) => ("status-color-profile", vec![name(profile)], false),
        };
        let yellow = yellow || self.beside.iter().any(|other| other.status(on).yellow);
        ColorStatus { key, args, yellow }
    }
}

/// The display of the Settings window, for the View tab's Display Size, and whether the rows that
/// measure it are open.
#[derive(Clone, Copy, Debug)]
pub struct DisplayShown<'a> {
    pub display: &'a Display,
    pub measuring: bool,
}

/// What the row's button Calibrate… runs with `on`, Done with `on` false: the Settings window's
/// own, as a click on a tab is, and no command of the registry.
pub const DISPLAY_CALIBRATE: &str = "settings.display.calibrate";

/// Where a display's pixels per inch in effect come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// A width kept by a ruler for this display.
    Ruler,
    /// The system's size.
    System,
    /// No usable size: [`ASSUMED`].
    Unknown,
}

/// A width kept by a ruler for a display (`Arrangement::displays`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptDisplay {
    pub name: String,
    /// The system's size when it was kept, millimeters; 0 × 0 for none.
    pub reported: [f64; 2],
    /// The display's width by the ruler, millimeters.
    pub width: f64,
    /// [`Display::model`]; none too in what was kept before View knew it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<[u32; 2]>,
}

/// The logical pixels per inch taken from a display, and how far its two axes may differ.
pub const SANE: RangeInclusive<f64> = 50.0..=400.0;
pub const AXES: f64 = 0.05;
/// The pixels per inch of a display of unknown size, and of a window with none reported.
pub const ASSUMED: f64 = 72.0;
/// How far a reported size may be from the one a width was kept with, on each axis.
const SAME_SIZE: f64 = 0.01;
/// The size macOS makes up for a display without EDID, 72 pixels an inch from its bounds
/// ([Apple](https://developer.apple.com/documentation/coregraphics/cgdisplayscreensize(_:))), and
/// how close to it a size counts as that.
const MADE_UP: f64 = 72.0;
const MADE_UP_WITHIN: f64 = 0.05;
/// Millimeters in an inch.
const INCH: f64 = 25.4;

/// The logical pixels per inch of `display` and their source.
pub fn ppi(display: &Display, kept: &[KeptDisplay]) -> (f64, Measure) {
    if let Some(entry) = kept_for(display, kept) {
        let ppi = display.logical[0] * INCH / entry.width;
        if SANE.contains(&ppi) {
            return (ppi, Measure::Ruler);
        }
    }
    match system(display) {
        Some(ppi) => (ppi, Measure::System),
        None => (ASSUMED, Measure::Unknown),
    }
}

/// The pixels per inch in effect of a window on `display`, and their source: [`ASSUMED`] and none
/// with no display.
pub(crate) fn in_effect(display: Option<&Display>, kept: &[KeptDisplay]) -> (f64, Option<Measure>) {
    match display {
        Some(display) => {
            let (ppi, measure) = ppi(display, kept);
            (ppi, Some(measure))
        }
        None => (ASSUMED, None),
    }
}

/// The width kept for `display`: of the same model, or of the same name where either has none, kept at a reported size within 1 % of its own
/// on each axis, none matched by none alone.
pub(crate) fn kept_for<'a>(display: &Display, kept: &'a [KeptDisplay]) -> Option<&'a KeptDisplay> {
    let now = reported_or_none(display);
    kept.iter().find(|entry| {
        let same = match (entry.model, display.model) {
            (Some(then), Some(now)) => then == now,
            _ => entry.name == display.name,
        };
        same && entry.reported.iter().zip(now).all(|(&then, now)| {
            if then == 0.0 || now == 0.0 {
                then == now
            } else {
                (now - then).abs() <= SAME_SIZE * then
            }
        })
    })
}

/// The reported size, 0 × 0 for none, as a kept width stores it.
pub(crate) fn reported_or_none(display: &Display) -> [f64; 2] {
    match display.reported {
        Some([width, height]) if width > 0.0 && height > 0.0 => [width, height],
        _ => [0.0, 0.0],
    }
}

/// The system's pixels per inch along the width; none where the size is nonsense: none or 0, out of
/// [`SANE`], the two axes more than [`AXES`] apart, or the size macOS makes up.
fn system(display: &Display) -> Option<f64> {
    let [width, height] = display.reported?;
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    let x = display.logical[0] * INCH / width;
    let y = display.logical[1] * INCH / height;
    let sane = SANE.contains(&x) && SANE.contains(&y);
    let together = (x - y).abs() <= AXES * x.min(y);
    let made_up = (x - MADE_UP).abs() <= MADE_UP_WITHIN && (y - MADE_UP).abs() <= MADE_UP_WITHIN;
    (sane && together && !made_up).then_some(x)
}

/// The kept widths of a stored form, each read alone: an entry that is not one is dropped, the
/// rest kept.
pub(crate) fn read_kept<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<KeptDisplay>, D::Error> {
    let stored = serde_json::Value::deserialize(from)?;
    let entries = stored.as_array().into_iter().flatten();
    let kept = entries.filter_map(|entry| {
        let kept: KeptDisplay = serde_json::from_value(entry.clone()).ok()?;
        let [width, height] = kept.reported;
        let sizes = [width, height].iter().all(|v| v.is_finite() && *v >= 0.0);
        (sizes && kept.width.is_finite() && kept.width > 0.0).then_some(kept)
    });
    Ok(kept.collect())
}

/// The settings of `app.display.size`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisplaySizeSettings {
    /// The display the length was measured on.
    pub display: Display,
    /// The line's length in millimeters as View drew it.
    pub drawn: f64,
    /// What the ruler shows; without it the display's kept width is dropped.
    #[serde(default)]
    pub length: Option<f64>,
    /// The unit of `length`; millimeters by default.
    #[serde(default)]
    pub unit: Units,
}

/// `app.display.size`.
pub(crate) struct DisplaySize;

impl Command for DisplaySize {
    type Settings = DisplaySizeSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DISPLAY_SIZE)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: DisplaySizeSettings) -> Result<NoOutput, Error> {
        let length = s.length.map(|length| match s.unit {
            Units::Millimeters => length,
            Units::Inches => length * INCH,
            Units::Points => length * INCH / 72.0,
        });
        cx.session().set_display_size(&s.display, s.drawn, length)?;
        Ok(NoOutput {})
    }
}

/// The settings of [`APP_DISPLAY_PROFILE`].
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DisplayProfileSettings {
    on: bool,
}

/// [`APP_DISPLAY_PROFILE`].
pub(crate) struct UseDisplayProfile;

impl Command for UseDisplayProfile {
    type Settings = DisplayProfileSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(APP_DISPLAY_PROFILE)
    }

    fn run(&self, cx: &mut RunContext<'_>, s: DisplayProfileSettings) -> Result<NoOutput, Error> {
        (cx.session()).set_application(|arrangement| arrangement.display_profile = s.on);
        Ok(NoOutput {})
    }
}

impl Session {
    /// The widths kept by a ruler for the displays (`Arrangement::displays`).
    pub fn kept_displays(&self) -> &[KeptDisplay] {
        &self.start_arrangement().displays
    }

    /// How many lengths of a ruler were taken in this session: a window that typed one learns by it
    /// that the length was not refused.
    pub fn lengths_taken(&self) -> u64 {
        self.lengths_taken
    }

    /// Keeps the width of `display` a ruler gives: its width in effect × `length` / `drawn`, both in
    /// millimeters, in place of an earlier one; without `length` the kept width is dropped. Every
    /// view on a display of that key takes the new value at once.
    pub(crate) fn set_display_size(
        &mut self,
        display: &Display,
        drawn: f64,
        length: Option<f64>,
    ) -> Result<(), Error> {
        let kept = self.kept_displays();
        let mut list: Vec<KeptDisplay> = (kept.iter())
            .filter(|entry| kept_for(display, std::slice::from_ref(entry)).is_none())
            .cloned()
            .collect();
        if let Some(length) = length {
            let (now, _) = ppi(display, kept);
            let width = display.logical[0] * INCH / now * length / drawn;
            let taken = display.logical[0] * INCH / width;
            if !(drawn.is_finite() && drawn > 0.0 && width.is_finite() && SANE.contains(&taken)) {
                return Err(Error::new("command.settings")
                    .arg("id", APP_DISPLAY_SIZE.as_str())
                    .arg("reason", "a length the ruler shows"));
            }
            list.push(KeptDisplay {
                name: display.name.clone(),
                reported: reported_or_none(display),
                width,
                model: display.model,
            });
            self.lengths_taken += 1;
        }
        self.set_application(|arrangement| arrangement.displays = list.clone());
        for window in self.windows().to_vec() {
            self.place(window, None, None);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(name: &str, logical: [f64; 2], reported: Option<[f64; 2]>) -> Display {
        Display {
            name: name.to_string(),
            logical,
            reported,
            model: None,
        }
    }

    /// the Mac's two displays, the bounds, the axes, the size macOS makes
    /// up, and a width kept by a ruler.
    #[test]
    fn a_displays_pixels_per_inch() {
        let wide = display("Wide", [5120.0, 1440.0], Some([1204.1, 338.7]));
        let (ppi_wide, measure) = ppi(&wide, &[]);
        assert_eq!(
            (format!("{ppi_wide:.1}"), measure),
            ("108.0".into(), Measure::System)
        );
        let built_in = display("Built-in", [1496.0, 967.0], Some([345.4, 223.3]));
        let (value, measure) = ppi(&built_in, &[]);
        assert_eq!(
            (format!("{value:.1}"), measure),
            ("110.0".into(), Measure::System)
        );
        for reported in [None, Some([0.0, 0.0])] {
            let none = display("None", [1920.0, 1080.0], reported);
            assert_eq!(ppi(&none, &[]), (ASSUMED, Measure::Unknown), "{reported:?}");
        }
        // The bounds: logical pixels over a size of 25.4 mm on each axis are the pixels per inch.
        let at = |value: f64| display("At", [value, value], Some([INCH, INCH]));
        for (value, measure) in [
            (49.9, Measure::Unknown),
            (50.0, Measure::System),
            (400.0, Measure::System),
            (400.1, Measure::Unknown),
        ] {
            assert_eq!(ppi(&at(value), &[]).1, measure, "{value}");
        }
        // The axes: 100 across, 105 and 105.1 down.
        let axes = |down: f64| display("Axes", [100.0, down], Some([INCH, INCH]));
        assert_eq!(ppi(&axes(105.0), &[]).1, Measure::System);
        assert_eq!(ppi(&axes(105.1), &[]).1, Measure::Unknown);
        // macOS's estimate for a display without EDID: 2.835 pixels a millimeter, 72.01.
        let estimate = [1496.0 / 2.835, 967.0 / 2.835];
        let made_up = display("Built-in", [1496.0, 967.0], Some(estimate));
        assert_eq!(ppi(&made_up, &[]), (ASSUMED, Measure::Unknown));
        // A width kept by a ruler, at a reported size 0.9 % off on each axis: taken, over a
        // nonsense report too; of another name, or 1.1 % off: not.
        let kept = |name: &str, off: f64| KeptDisplay {
            name: name.to_string(),
            reported: [345.4 * off, 223.3 * off],
            width: 352.0,
            model: None,
        };
        let ruler = 1496.0 * INCH / 352.0;
        assert_eq!(
            ppi(&built_in, &[kept("Built-in", 1.009)]),
            (ruler, Measure::Ruler)
        );
        let nonsense = display("Built-in", [1496.0, 967.0], Some([345.4, 100.0]));
        assert_eq!(ppi(&nonsense, &[]).1, Measure::Unknown);
        let then = KeptDisplay {
            reported: [345.4, 100.0],
            ..kept("Built-in", 1.0)
        };
        assert_eq!(ppi(&nonsense, &[then]), (ruler, Measure::Ruler));
        for other in [kept("Wide", 1.0), kept("Built-in", 1.011)] {
            assert_eq!(ppi(&built_in, &[other]).1, Measure::System);
        }
        // the system's language names the same display anew; its model stays. An entry
        // of before, read without one, goes by the name.
        let numbered = Display {
            model: Some([1552, 41_039]),
            ..built_in.clone()
        };
        let of = |name: &str, model: u32| KeptDisplay {
            model: Some([1552, model]),
            ..kept(name, 1.0)
        };
        let before = r#"{"name":"Built-in","reported":[345.4,223.3],"width":352.0}"#;
        let before: KeptDisplay = serde_json::from_str(before).expect("the form of before");
        for (entry, measure) in [
            (of("Integriert", 41_039), Measure::Ruler),
            (of("Built-in", 41_040), Measure::System),
            (before, Measure::Ruler),
        ] {
            let kept = [entry];
            assert_eq!(ppi(&numbered, &kept).1, measure, "{kept:?}");
        }
    }
}
