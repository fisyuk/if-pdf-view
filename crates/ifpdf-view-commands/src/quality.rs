//! Quality control: the Quality Control section with its
//! palette of tools, of which at most one is on in a window, the command `check.pick` that picks
//! it, and what the tools with marks share. A tool registers its own [`Check`] and edits nothing
//! here; Total ink coverage (`view.coverage`) is a built-in extension (`ifpdf-view-marks`), its
//! marking one of the core's passes (`meter.rs`, `over_of`).

use std::borrow::Cow;
use std::sync::Arc;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{RunContext, Session, WindowId};
use crate::arrangement::Arrangement;
use crate::registry::{Command, CommandId, NoOutput, Spec};
use crate::texts::TextKey;
use crate::{
    Check, CheckGroup, CheckSpec, Content, Error, Invocation, PaletteGroup, PaletteItem, Panel,
    PanelSpec, PanelView, Registrar, Text,
};

/// `check.pick`: the quality control tool that is on in the window.
pub const CHECK_PICK: CommandId = CommandId::new("check.pick");
/// The Quality Control section.
pub const QUALITY: &str = "view.quality";
/// The tool Total ink coverage: the places over the total coverage limit, marked.
pub const COVERAGE: &str = "view.coverage";
/// Fading's least and most in percent: the artwork in its own colors, a
/// white sheet. One for every tool that marks places and fades the rest.
pub(crate) const FADING_RANGE: [u32; 2] = [0, 100];
/// The settings of `check.pick`: the tool; `on` turns it on, or off if it is the one that is
/// on; left out, switched.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickSettings {
    pub id: String,
    #[serde(default)]
    pub on: Option<bool>,
}

/// A Fading asked for, clamped to 0 to 100.
pub(crate) fn clamp_fading(percent: i64) -> u32 {
    let [least, most] = FADING_RANGE;
    percent.clamp(i64::from(least), i64::from(most)) as u32
}

/// The color of a tool's marks: one of the seven ready ones, written by its
/// name, or any other of the display's sRGB, written `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MarkColor([u8; 3]);

impl MarkColor {
    /// The ready colors in the order of their squares: the tools' four, then
    /// three more.
    pub const READY: [MarkColor; 7] = [
        MarkColor([220, 0, 0]),
        MarkColor([0, 150, 0]),
        MarkColor([0, 70, 255]),
        MarkColor([230, 0, 200]),
        MarkColor([255, 140, 0]),
        MarkColor([0, 180, 200]),
        MarkColor([130, 80, 0]),
    ];
    const NAMES: [&str; 7] = ["red", "green", "blue", "magenta", "orange", "cyan", "brown"];

    pub fn new(rgb: [u8; 3]) -> MarkColor {
        MarkColor(rgb)
    }

    /// The display's sRGB.
    pub fn rgb(self) -> [u8; 3] {
        self.0
    }

    /// The name of a ready color.
    fn ready(self) -> Option<&'static str> {
        let mut named = MarkColor::READY.into_iter().zip(MarkColor::NAMES);
        named
            .find(|(ready, _)| *ready == self)
            .map(|(_, name)| name)
    }

    /// The stored and the settings' form: a ready color's name, else `#rrggbb`.
    pub fn name(self) -> String {
        let [r, g, b] = self.0;
        self.ready()
            .map_or_else(|| format!("#{r:02x}{g:02x}{b:02x}"), String::from)
    }

    /// The color's name for a person: a ready one's, else `#rrggbb`.
    pub(crate) fn words(self) -> Text {
        match self.ready() {
            Some(name) => key(&format!("look-{name}")),
            None => Text::Plain(self.name()),
        }
    }

    /// A ready color by its name, or `#rrggbb` in either case of letters.
    fn read(text: &str) -> Option<MarkColor> {
        let mut named = MarkColor::READY.into_iter().zip(MarkColor::NAMES);
        if let Some((ready, _)) = named.find(|(_, name)| *name == text) {
            return Some(ready);
        }
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some(MarkColor([r, g, b]))
    }

    /// The color of a stored form; any other words are the default, red.
    pub fn of(text: &str) -> MarkColor {
        MarkColor::read(text).unwrap_or_default()
    }

    /// The color of a stored form; any other words are `default`.
    pub(crate) fn or(text: &str, default: MarkColor) -> MarkColor {
        MarkColor::read(text).unwrap_or(default)
    }
}

impl Default for MarkColor {
    fn default() -> MarkColor {
        MarkColor::READY[0]
    }
}

impl TryFrom<String> for MarkColor {
    type Error = String;

    fn try_from(text: String) -> Result<MarkColor, String> {
        MarkColor::read(&text).ok_or_else(|| {
            format!(
                "{text} is neither #rrggbb nor one of {:?}",
                MarkColor::NAMES
            )
        })
    }
}

impl From<MarkColor> for String {
    fn from(color: MarkColor) -> String {
        color.name()
    }
}

impl JsonSchema for MarkColor {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("MarkColor")
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let names = MarkColor::NAMES.join("|");
        json_schema!({ "type": "string", "pattern": format!("^({names}|#[0-9A-Fa-f]{{6}})$") })
    }
}

/// What a Fading of `fading` percent leaves of the artwork, as `Look::artwork` says:
/// `100 − fading`.
pub(crate) fn artwork(fading: u32) -> u8 {
    let [_, most] = FADING_RANGE;
    u8::try_from(most - fading.min(most)).unwrap_or(u8::MAX)
}

pub(crate) fn run(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// Ends the window's message of an earlier refusal of a tool, the code of which starts with
/// `prefix`: a command of the tool is done.
pub(crate) fn done(cx: &mut RunContext<'_>, prefix: &str) {
    if let Some(window) = cx.window() {
        cx.session().with_view(window, |view| {
            let of_tool = |error: &mut Error| error.code.starts_with(prefix);
            view.message.take_if(of_tool);
        });
    }
}

/// The settings of `repeat.color`, as every tool's color command takes them.
///
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkColorSettings {
    pub color: MarkColor,
}

/// What the picker of a mark's color shows: the Window knows no tool by it.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkPick {
    /// Whose marks: the tool, and which of them.
    pub title: Text,
    pub color: MarkColor,
    /// The color's command with its settings but the color.
    command: Invocation,
    /// A run sets the color by its settings `r`, `g` and `b`, not by `color`.
    channels: bool,
}

/// What a command that takes a color answers the picker of its mark: its
/// title and color for the command with its settings but the color; `None` where its mark is
/// not there.
pub type ColorPick = Arc<dyn Fn(&Session, &Invocation) -> Option<MarkPick> + Send + Sync>;

/// A command that takes a color, with its answer to the picker, as registered.
#[derive(Clone)]
pub(crate) struct PickEntry {
    pub(crate) command: &'static str,
    pub(crate) pick: ColorPick,
}

impl MarkPick {
    /// The picker of `command`'s color, which a run sets by its setting `color`.
    pub fn new(title: Text, color: MarkColor, command: &Invocation) -> MarkPick {
        MarkPick {
            title,
            color,
            command: command.clone(),
            channels: false,
        }
    }

    /// A guest's picker: a run of `command` sets the color by its settings `r`, `g`, `b`.
    pub(crate) fn channels(title: Text, color: MarkColor, command: Invocation) -> MarkPick {
        MarkPick {
            title,
            color,
            command,
            channels: true,
        }
    }

    /// The ready colors and their names.
    pub fn ready(&self) -> impl Iterator<Item = (Text, MarkColor)> {
        MarkColor::READY.into_iter().map(|one| (one.words(), one))
    }

    /// What sets `color`.
    pub fn run(&self, color: MarkColor) -> Invocation {
        let mut run = self.command.clone();
        if let Some(settings) = run.settings.as_object_mut() {
            if self.channels {
                let [r, g, b] = color.rgb();
                settings.extend([("r", r), ("g", g), ("b", b)].map(|(k, v)| (k.into(), json!(v))));
            } else {
                settings.insert("color".to_string(), json!(color));
            }
        }
        run
    }

    /// Whether its marks are still there to be colored.
    pub fn holds(&self, session: &Session) -> bool {
        session.mark_pick(&self.command).is_some()
    }
}

impl Session {
    /// What the picker opened by a swatch of [`MARK_PICKER`] shows, by the color's command and its
    /// settings but the color: that command's own answer, registered with it; `None` for a
    /// command that takes no color and for a row that is not there.
    pub fn mark_pick(&self, command: &Invocation) -> Option<MarkPick> {
        let entry = (self.picks.iter()).find(|entry| entry.command == command.id)?;
        (entry.pick)(self, command)
    }

    /// Takes the commands that take a color, given with the tools ([`Registrar::give_points`]).
    pub(crate) fn set_picks(&mut self, picks: Vec<PickEntry>) {
        self.picks = picks;
    }

    /// Takes the registered quality control tools, given with the tools and the panels
    /// ([`Registrar::give_points`]), in one order for the palette and the menu: by group, Find
    /// first, in a group as they registered.
    pub fn set_checks(&mut self, mut checks: Vec<Arc<dyn Check>>) {
        checks.sort_by_key(|check| check.spec().group);
        self.checks = checks;
    }

    /// Sets one of a marking tool's settings, marked for the store; every window with a tool on
    /// is marked again when it changes. No plate is asked for: a marking's look is the
    /// composite's.
    pub(crate) fn set_marks(&mut self, set: impl Fn(&mut Arrangement)) {
        self.set_application(set);
        for window in self.windows.clone() {
            self.sync_over(window);
        }
    }

    /// The quality control tools that can be put on, in the palette's
    /// order: those of [`Session::checks_offered`] that are not gray.
    pub fn checks(&self) -> impl Iterator<Item = &dyn Check> {
        (self.checks_offered()).filter(|check| !self.gray(check.spec().id))
    }

    /// The quality control tools that have their places in the menu and the palette, in the
    /// palette's order, gray ones among them ([`Session::gray`]).
    pub fn checks_offered(&self) -> impl Iterator<Item = &dyn Check> {
        (self.checks_known()).filter(|check| self.offers(check.spec().id))
    }

    /// Every quality control tool registered, offered or not.
    pub(crate) fn checks_known(&self) -> impl Iterator<Item = &dyn Check> {
        self.checks.iter().map(Arc::as_ref)
    }

    /// The quality control tool that is on in a window.
    pub fn check(&self, window: WindowId) -> Option<&dyn Check> {
        let id = self.views.get(&window)?.check?;
        self.checks().find(|check| check.spec().id == id)
    }

    /// The status line's part of the tool that is on in a window; none with none on.
    pub fn check_status(&self, window: WindowId) -> Option<Text> {
        let check = self.check(window)?;
        Some(check.status(&PanelView::new(self, window)))
    }

    /// `check.pick`: the registered tool `id` (`check.unknown` else, nothing changed) becomes the
    /// one that is on, or, `on` false, goes off if it is that one; left out, switched. The hand
    /// follows by [`Session::check_hand`]: `hand` for `check.pick`, not for the session's own puts.
    ///
    pub(super) fn pick_check(
        &mut self,
        window: WindowId,
        id: &str,
        on: Option<bool>,
        hand: bool,
    ) -> Result<(), Error> {
        let Some(id) = (self.checks.iter())
            .map(|c| c.spec().id)
            .find(|known| *known == id)
        else {
            return Err(Error::new("check.unknown").arg("id", id));
        };
        self.gray_tool(id)?;
        if !self.offers(id) {
            return Err(self.off_error(self.owner(id).unwrap_or(id)));
        }
        let before = self.view(window).and_then(|view| view.check);
        let was = before == Some(id);
        if on.unwrap_or(!was) {
            self.set_check(window, Some(id));
        } else if was {
            self.set_check(window, None);
        }
        let after = self.view(window).and_then(|view| view.check);
        if after == Some(id) {
            self.check_on(window, id);
        }
        self.sync_over(window);
        // The hand is the row's: what an extension puts on in a tab not shown leaves it.
        if self.is_shown(window) {
            self.check_hand(window, before, after, hand);
        }
        Ok(())
    }

    /// A section's check put on in place of another by `tool.pick` of its tool, the hand moved
    /// by the pick.
    pub(super) fn put_check(&mut self, window: WindowId, id: &'static str) {
        self.set_check(window, Some(id));
        self.check_on(window, id);
        self.sync_over(window);
    }
}

/// `check.pick`: no menu place of its own, its items are the Tools menu's, one for each tool; no
/// chord, no MCP tool.
struct Pick;

impl Command for Pick {
    type Settings = PickSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CHECK_PICK)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PickSettings) -> Result<NoOutput, Error> {
        if let Some(window) = cx.window() {
            let session = cx.session();
            session.pick_check(window, &settings.id, settings.on, true)?;
            // A check put on from the Tools menu stands in sight.
            if session.check(window).is_some() {
                session.show_section(window, QUALITY);
            }
        }
        Ok(NoOutput {})
    }
}

/// Registers `check.pick`; Simulate Seamless Print is the built-in extension `view.seamless`.
///
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Pick)
}

/// Total ink coverage's settings from the keys it kept before it became an extension,
/// read once.
pub(crate) fn coverage_before(a: &Arrangement) -> Option<serde_json::Value> {
    ifpdf_view_marks::coverage_before(&a.coverage_color, a.coverage_fading, a.coverage_limit)
}

/// The Quality Control section, registered before Inks.
pub(crate) fn panel() -> Box<dyn Panel> {
    Box::new(Quality)
}

pub(crate) fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

/// The place of the tip in a line of a tool's settings: its first amount's, one of two on a line
/// too.
fn tip_of(line: &mut Content) -> Option<&mut Option<Text>> {
    match line {
        Content::Amount { tip, .. } | Content::Heading { tip, .. } => Some(tip),
        Content::Line(first, second) => tip_of(first).or_else(|| tip_of(second)),
        _ => None,
    }
}

struct Quality;

impl Panel for Quality {
    fn spec(&self) -> PanelSpec {
        PanelSpec::side(QUALITY)
    }

    /// The palette, a group for each group with a tool, in the session's order, and each switch
    /// (Simulate Seamless Print) joined to the last; then, with a tool on, its settings, its
    /// note the tip of their first amount; then the switches' rows,
    /// after a hairline under a tool's.
    fn content(&self, cx: &PanelView<'_>) -> Content {
        let session = cx.session();
        let picked = session.check(cx.window());
        let id = picked.map(|check| check.spec().id);
        let specs: Vec<CheckSpec> = session.checks_offered().map(Check::spec).collect();
        let item = |spec: &CheckSpec| {
            let on = id == Some(spec.id);
            PaletteItem {
                icon: spec.icon,
                label: Text::Key(TextKey::check_title(spec.id)),
                on,
                run: run(CHECK_PICK, json!({ "id": spec.id, "on": !on })),
                note: None,
                enabled: !session.gray(spec.id),
            }
        };
        let groups = specs
            .chunk_by(|one, next| one.group == next.group)
            .filter_map(|tools| {
                let name = match tools.first()?.group {
                    CheckGroup::Find => "check-group-find",
                    CheckGroup::Simulate => "check-group-simulate",
                };
                Some(PaletteGroup {
                    label: key(name),
                    items: tools.iter().map(item).collect(),
                    joined: false,
                })
            });
        let switches: Vec<_> = session.switches().filter_map(|s| s.part(cx)).collect();
        let (entries, rows): (Vec<_>, Vec<_>) = switches.into_iter().unzip();
        let groups = groups.chain(entries);
        let mut items = vec![Content::Palette(groups.collect())];
        if let Some(check) = picked {
            let mut settings = check.settings(cx);
            if let Some(tip) = settings.iter_mut().find_map(tip_of) {
                *tip = check.note(cx);
            }
            items.extend(settings);
        }
        let repeat: Vec<Content> = rows.into_iter().flatten().collect();
        if picked.is_some() && !repeat.is_empty() {
            items.push(Content::Rule);
        }
        items.extend(repeat);
        Content::List(items)
    }
}
