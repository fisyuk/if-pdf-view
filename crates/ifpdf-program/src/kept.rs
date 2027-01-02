//! What a program keeps of its windows and its settings whatever it shows, and how the panels of a
//! window stand.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::LANGUAGES;
use crate::keys::{Chord, Key, Mods};
use crate::own_toolbar::OwnToolbar;
use crate::panels::PanelSpec;

/// The drawer's width: default, least, most; logical pixels.
pub const DRAWER_WIDTH: [f64; 3] = [240.0, 160.0, 480.0];
/// The width of the column the drawers of an arrangement with a panel to work in stand in: default,
/// least, most; logical pixels.
pub const COLUMN_WIDTH: [f64; 3] = [240.0, 160.0, 640.0];
/// Its first width where a panel in it is read in a wide column.
#[doc(hidden)]
pub const COLUMN_WIDE: f64 = 360.0;
/// The side panel's width: default, least, most; logical pixels.
pub const SIDE_WIDTH: [f64; 3] = [280.0, 200.0, 480.0];
/// The size of the Help window's text: default, least, most; percent.
pub const HELP_TEXT: [u32; 3] = [100, 100, 200];
/// The sizes the Help window's buttons and keys go through; percent.
pub const HELP_TEXT_STEPS: [u32; 6] = [100, 110, 125, 150, 175, 200];

/// The stored word of [`Kept::checks`] while the person was not asked yet.
#[doc(hidden)]
pub const CHECKS_UNASKED: &str = "ask";

/// What a button or a key of the Help window does to its text's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTextStep {
    Larger,
    Smaller,
    /// Back to the default.
    Usual,
}

impl HelpTextStep {
    pub const ALL: [HelpTextStep; 3] = [
        HelpTextStep::Larger,
        HelpTextStep::Smaller,
        HelpTextStep::Usual,
    ];

    /// The keys that do it in the Help window, the shown one first. The registry binds them to the
    /// page's zoom, so no command of the help can have them.
    pub const fn chords(self) -> &'static [Chord] {
        const fn primary(key: Key) -> Chord {
            Chord::new(Mods::PRIMARY, key)
        }
        match self {
            // With Shift it is the + of a US keyboard; so the - too, for the two are a pair.
            HelpTextStep::Larger => {
                const {
                    &[
                        primary(Key::Equal),
                        Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Equal),
                    ]
                }
            }
            HelpTextStep::Smaller => {
                const {
                    &[
                        primary(Key::Minus),
                        Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Minus),
                    ]
                }
            }
            HelpTextStep::Usual => const { &[primary(Key::Digit0)] },
        }
    }

    /// What `chord` does, if it is one of theirs.
    pub fn of(chord: Chord) -> Option<HelpTextStep> {
        (HelpTextStep::ALL.into_iter()).find(|step| step.chords().contains(&chord))
    }

    /// The size after it from `percent`: the next of [`HELP_TEXT_STEPS`], `percent` itself at an end.
    pub fn from(self, percent: u32) -> u32 {
        let mut steps = HELP_TEXT_STEPS.into_iter();
        let next = match self {
            HelpTextStep::Larger => steps.find(|step| *step > percent),
            HelpTextStep::Smaller => steps.rfind(|step| *step < percent),
            HelpTextStep::Usual => Some(HELP_TEXT[0]),
        };
        next.unwrap_or(percent)
    }
}

/// A section of the side panel in the user's order; or the entry of a drawer with a full mode,
/// for its `full` alone: no section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionState {
    pub id: String,
    pub open: bool,
    pub folded: bool,


    #[serde(default)]
    pub full: bool,
}

impl SectionState {
    fn new(id: &str) -> SectionState {
        SectionState {
            id: id.to_string(),
            open: true,
            folded: false,
            full: false,
        }
    }
}

/// How the panels of a window stand: what an arrangement by name has apart from the usual one.
/// Whether a panel is seen, whatever its form, says
/// `Session::in_sight`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelLayout {
    /// The side panel is shown.
    pub side: bool,
    /// The panel id of the drawer opened last. Which one stands says `Session::open_drawer`.
    pub drawer: Option<String>,
    /// Logical pixels; of the one that stands, `Session::drawer_width`.
    pub drawer_width: f64,
    pub side_width: f64,
    /// The user's order of the sections; an id no longer registered stays, not shown, and so
    /// does the entry of a drawer with a full mode.
    pub sections: Vec<SectionState>,
}

/// An arrangement by name as a person left it, apart from the usual one.
///
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedLayout {
    #[serde(flatten)]
    pub layout: PanelLayout,
    /// The width the person gave the column ([`COLUMN_WIDTH`]), apart from that of a drawer at the
    /// left, which every entry has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_width: Option<f64>,
    /// What the person showed (`true`) or hid against the declaration, drawers and sections alike: a
    /// newer declaration rules over all the rest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chosen: BTreeMap<String, bool>,
}

/// The entries by the name of an arrangement, each read alone: one that cannot be read is dropped.
fn read_each<'de, D, T>(from: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value: Value = Deserialize::deserialize(from)?;
    let Value::Object(entries) = value else {
        return Ok(BTreeMap::new());
    };
    let read = |(id, value): (String, Value)| match serde_json::from_value(value) {
        Ok(entry) => Some((id, entry)),
        Err(error) => {
            tracing::warn!(arrangement = %id, %error, "a stored entry of an arrangement is not readable: dropped alone");
            None
        }
    };
    Ok(entries.into_iter().filter_map(read).collect())
}

/// What a program keeps of its windows and its settings whatever it shows; its keys stand at the top
/// level of the stored form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[doc(hidden)]
pub struct Kept {
    pub version: u32,
    pub toolbar: bool,
    /// The usual layout of the panels; its keys stand at the top level of the stored form.
    #[serde(flatten)]
    pub layout: PanelLayout,
    /// The layouts a person changed in the arrangements of the extensions, by their ids; one nobody
    /// changed is as its extension declares it and has no entry.
    #[serde(
        default,
        deserialize_with = "read_each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub arrangements: BTreeMap<String, NamedLayout>,
    /// The toolbars a person put together, by the arrangement whose list is in effect, the
    /// usual one under an empty name: one for the program, in every window. One nobody changed has no
    /// entry. Reset Layout keeps them.
    #[serde(
        default,
        deserialize_with = "read_each",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub own_toolbars: BTreeMap<String, OwnToolbar>,
    /// The setting "Keep Timing Logs of Files", one for the
    /// application: absent in the older stored forms, read as on.
    #[serde(
        default = "keep_logs_default",
        skip_serializing_if = "is_keep_logs_default"
    )]
    pub keep_logs: bool,
    /// The interface's language, `en` or `ru`; absent or another value, `en`.
    #[serde(
        default = "language_default",
        skip_serializing_if = "is_language_default"
    )]
    pub language: String,
    /// Whether the program looks for a new version of itself:
    /// `ask`, `auto` or `manual`; absent or another value, `ask`: the person was not asked yet.
    /// Stored only while it is not the default.
    #[serde(default = "checks_default", skip_serializing_if = "is_checks_default")]
    pub checks: String,
    /// The size of the Help window's text, percent ([`HELP_TEXT`]); absent, the default. Stored only
    /// while not the default.
    #[serde(
        default = "help_text_default",
        skip_serializing_if = "is_help_text_default"
    )]
    pub help_text: u32,
    /// Each extension's own settings, JSON under its id, at most `guest::SETTINGS_MAX`
    /// bytes, written by its query of saving. Reset Layout
    /// keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extension_settings: BTreeMap<String, serde_json::Value>,
    /// The extensions switched off, by id: each on by default, so only an off one is kept.
    /// Reset Layout keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, bool>,
    /// The chosen set of keyboard shortcuts, by its id; absent, or
    /// one that names no set, Standard. The two are kept as they were read, whatever this build
    /// does not know in them, and read piece by piece (`Session::key_sets`). Reset Layout
    /// keeps them. Stored only while there are any.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub key_set: Value,
    /// The person's own sets, each with its id, its name and its entries in the order they were
    /// made: a row and its keys.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub key_sets: Value,
}

fn is_help_text_default(percent: &u32) -> bool {
    *percent == help_text_default()
}

fn is_keep_logs_default(on: &bool) -> bool {
    *on == keep_logs_default()
}

fn is_language_default(language: &String) -> bool {
    *language == language_default()
}

fn help_text_default() -> u32 {
    HELP_TEXT[0]
}

fn checks_default() -> String {
    CHECKS_UNASKED.to_string()
}

fn is_checks_default(checks: &String) -> bool {
    *checks == checks_default()
}

#[doc(hidden)]
pub fn language_default() -> String {
    LANGUAGES[0].to_string()
}

fn keep_logs_default() -> bool {
    true
}

/// A width clamped to `[least, most]`; a width that is not a number is the default.
#[doc(hidden)]
pub fn clamp(width: f64, [default, least, most]: [f64; 3]) -> f64 {
    if width.is_finite() {
        width.clamp(least, most)
    } else {
        default
    }
}

impl PanelLayout {
    /// The side panel shown, no drawer open, the default widths, every side panel open and unfolded
    /// in registration order.
    pub fn defaults(panels: &[PanelSpec]) -> PanelLayout {
        PanelLayout {
            side: true,
            drawer: None,
            drawer_width: DRAWER_WIDTH[0],
            side_width: SIDE_WIDTH[0],
            sections: Vec::new(),
        }
        .merge(panels)
    }

    /// A stored layout against today's panels: an id no longer registered stays where it
    /// was; a side panel missing comes open and unfolded before the first listed side panel
    /// registered after it, with none to the end; a drawer with a full mode has an entry too, a
    /// missing one at the end; an open drawer that is not a registered drawer closes;
    /// the widths are clamped.
    #[doc(hidden)]
    pub fn merge(mut self, panels: &[PanelSpec]) -> PanelLayout {
        let mut seen: Vec<String> = Vec::new();
        self.sections.retain(|section| {
            let first = !seen.contains(&section.id);
            seen.push(section.id.clone());
            first
        });
        let sides: Vec<&PanelSpec> = panels.iter().filter(|spec| spec.is_side()).collect();
        for (index, spec) in sides.iter().enumerate() {
            if self.section(spec.id).is_none() {
                let after = sides.get(index + 1..).unwrap_or_default();
                let before = (self.sections.iter())
                    .position(|section| after.iter().any(|next| next.id == section.id));
                let at = before.unwrap_or(self.sections.len());
                self.sections.insert(at, SectionState::new(spec.id));
            }
        }
        for spec in panels {
            if spec.is_drawer() && spec.full_mode && self.section(spec.id).is_none() {
                self.sections.push(SectionState::new(spec.id));
            }
        }
        if self
            .drawer
            .as_deref()
            .is_some_and(|id| !panels.iter().any(|p| p.is_drawer() && p.id == id))
        {
            self.drawer = None;
        }
        self.drawer_width = clamp(self.drawer_width, DRAWER_WIDTH);
        self.side_width = clamp(self.side_width, SIDE_WIDTH);
        self
    }

    /// The state of the section `id`.
    pub fn section(&self, id: &str) -> Option<&SectionState> {
        self.sections.iter().find(|section| section.id == id)
    }
}

impl Kept {
    /// The toolbar shown, the panels by [`PanelLayout::defaults`], every setting its default, in the
    /// form of the number `version`.
    pub fn defaults(version: u32, panels: &[PanelSpec]) -> Kept {
        Kept {
            version,
            toolbar: true,
            layout: PanelLayout::defaults(panels),
            arrangements: BTreeMap::new(),
            own_toolbars: BTreeMap::new(),
            keep_logs: keep_logs_default(),
            language: language_default(),
            checks: checks_default(),
            help_text: help_text_default(),
            extension_settings: BTreeMap::new(),
            extensions: BTreeMap::new(),
            key_set: Value::Null,
            key_sets: Value::Null,
        }
    }

    /// The panels against today's ([`PanelLayout::merge`]) and the size of the help's text held to
    /// its bounds.
    pub fn merge(mut self, panels: &[PanelSpec]) -> Kept {
        self.layout = self.layout.merge(panels);
        let [_, least, most] = HELP_TEXT;
        self.help_text = self.help_text.clamp(least, most);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::HelpTextStep;
    use crate::keys::{Chord, Key, Mods};

    /// a step from a size, at both ends and between two steps, and back to the usual one.
    #[test]
    fn the_steps_of_the_help_text() {
        let through = |step: HelpTextStep, first: u32| -> Vec<u32> {
            let next = |percent: &u32| Some(step.from(*percent)).filter(|next| next != percent);
            std::iter::successors(Some(first), next).collect()
        };
        assert_eq!(
            through(HelpTextStep::Larger, 100),
            [100, 110, 125, 150, 175, 200]
        );
        assert_eq!(
            through(HelpTextStep::Smaller, 200),
            [200, 175, 150, 125, 110, 100]
        );
        assert_eq!(HelpTextStep::Larger.from(130), 150);
        assert_eq!(HelpTextStep::Smaller.from(130), 125);
        assert_eq!(
            [100, 130, 200].map(|p| HelpTextStep::Usual.from(p)),
            [100; 3]
        );
        // The + of a US keyboard and the - beside it, both with Shift.
        let with_shift = [Key::Equal, Key::Minus]
            .map(|key| HelpTextStep::of(Chord::new(Mods::PRIMARY.with(Mods::SHIFT), key)));
        let steps = [HelpTextStep::Larger, HelpTextStep::Smaller];
        assert_eq!(with_shift, steps.map(Some));
    }
}
