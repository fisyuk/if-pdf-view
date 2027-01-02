//! The tab Differences: a view of its own on the document of the
//! second of two linked files of a window. It is no file: it stands where its second file stands, is
//! as that one is, and goes with either of the two. With it the search for the places where the two
//! pages differ, their marks and the section Differences.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_compare::{
    Fault, Ink, InkKind, MAX_SIDE, MM, Mode, Overview, OverviewPart, Packed, Page, Pair, Place,
    Placement, Plan, Settings, Sheet, Side, Tile, Trust, Turn, Unlike, Want, ZoneUnlike,
    find_place, tile_size,
};
use ifpdf_view_document::Tilt;
use ifpdf_view_drawing::{
    DrawError, Drawn, Look, ObjectProfiles, Region, TILE_SIDE,
    work::{Budget, last_grant, with_call_want},
};
use ifpdf_view_qc::{Differ, METER_PPI, Marks};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::barcodes::{User, bound, bound_in};
use super::quality::clamp_fading;
use super::schedule::{census_spots, plates_request};
use super::simulation::Gift;
use super::timing::CallLog;
use super::{
    DocumentId, Kind, Next, Running, Session, WindowId, draw_error, guarded, raise_picture, trial,
};
use crate::Error;
use crate::builtin::TAB_DIFFERENCES;
use crate::extension::{
    CheckGroup, Content, Invocation, Panel, PanelContext, PanelSpec, PanelView, Registrar, Text,
};
use crate::info::InfoState;
use crate::inks::{Inks, ListedInk};
use crate::jobs::{Job, JobError, JobResult, JobStop, Jobs};
use crate::laid::Laid;
use crate::layers::ViewLayers;
use crate::link::{ONE_SCALE, Stand, one_scale};
use crate::points::Open;
use crate::points_tool::degrees_told;
use crate::registry::{Command, CommandId, MenuId, MenuPlace, NoOutput, Spec};
use crate::session::{Pressure, RunContext};
use crate::substrate::ViewSubstrate;
use crate::tabs::{Compared, RowId};
use crate::texts::TextKey;
use crate::view::{Crossing, DrawState, Marking, Orientation, View};

/// The section Differences.
pub(crate) const DIFFERENCES: &str = "view.differences";
/// How much the artwork is faded around the marks.
const FADING: CommandId = CommandId::new("differences.fading");
/// The setting Comparison Resolution.
pub(super) const RESOLUTION: CommandId = CommandId::new("differences.ppi");
/// The marks on the tabs of the two files too.
const ON_FILES: CommandId = CommandId::new("differences.on.files");



const COLORS: [[u8; 3]; 2] = [[0xff, 0x3b, 0x30], [0x1f, 0x6b, 0xff]];
/// How far a mark reaches past its pixel in a picture coarser than the comparison, in points of the
/// display.
const GROW: f64 = 1.2;
/// From how far a place of the pages off the one expected is told, in mm.
const FAR: f64 = 0.5;

/// The commands that change what a page looks like to check it, by their first word: off on the tab.
const CHECKS: [&str; 5] = ["break.", "check.", "flexo.", "misregistration.", "repeat."];

/// The process inks' names.
const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// The most characters of a file's name where rows and lines tell of several files.
pub const NAME_MOST: usize = 50;

/// `name` of at most [`NAME_MOST`] characters: a longer one loses its middle, so that its end and
/// the extension stay. On one line.
pub fn shortened(name: &str) -> String {
    let name: Vec<char> = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let half = NAME_MOST / 2;
    match (
        name.get(..half),
        name.get(name.len().saturating_sub(half - 1)..),
    ) {
        (Some(start), Some(end)) if name.len() > NAME_MOST => {
            let [start, end] = [start, end].map(|part| part.iter().collect::<String>());
            format!("{}…{}", start.trim_end(), end.trim_start())
        }
        _ => name.into_iter().collect(),
    }
}

/// The settings of `window.tab.differences`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DifferencesSettings {
    /// Whether the tab is shown; absent, the other way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
}

/// `window.tab.differences`.
struct Differences;

impl Command for Differences {
    type Settings = DifferencesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(TAB_DIFFERENCES).menu(MenuPlace::new(MenuId::Window, 1, 5))
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: DifferencesSettings,
    ) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", TAB_DIFFERENCES.as_str()))?;
        cx.session().show_differences(window, settings.on);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        Some(session.differences_seen(window))
    }
}

/// The settings of `differences.fading`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FadingSettings {
    /// In percent: 0 keeps the colors of the artwork, 100 makes a white sheet.
    pub percent: f64,
}

/// `differences.fading`.
struct DifferencesFading;

impl Command for DifferencesFading {
    type Settings = FadingSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(FADING)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: FadingSettings) -> Result<NoOutput, Error> {
        let percent = clamp_fading(settings.percent.round() as i64);
        cx.session()
            .set_application(|arrangement| arrangement.differences_fading = percent);
        Ok(NoOutput {})
    }
}

/// A Comparison Resolution: Auto or the one two files are compared at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ComparisonPpi {
    /// 300, less for a very large page.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "150")]
    Ppi150,
    #[serde(rename = "300")]
    Ppi300,
    #[serde(rename = "600")]
    Ppi600,
    #[serde(rename = "1200")]
    Ppi1200,
}

impl ComparisonPpi {
    /// The choices in the Settings window's order.
    pub const ALL: [ComparisonPpi; 5] = [
        ComparisonPpi::Auto,
        ComparisonPpi::Ppi150,
        ComparisonPpi::Ppi300,
        ComparisonPpi::Ppi600,
        ComparisonPpi::Ppi1200,
    ];

    /// The stored value: 0 for Auto, else pixels per inch.
    pub fn ppi(self) -> u32 {
        match self {
            ComparisonPpi::Auto => 0,
            ComparisonPpi::Ppi150 => 150,
            ComparisonPpi::Ppi300 => 300,
            ComparisonPpi::Ppi600 => 600,
            ComparisonPpi::Ppi1200 => 1200,
        }
    }

    /// The choice of a stored value; any other is Auto.
    pub fn of(ppi: u32) -> ComparisonPpi {
        (ComparisonPpi::ALL.into_iter())
            .find(|choice| choice.ppi() == ppi)
            .unwrap_or_default()
    }

    /// The settings' name: `auto` or the resolution.
    pub fn name(self) -> &'static str {
        match self {
            ComparisonPpi::Auto => "auto",
            ComparisonPpi::Ppi150 => "150",
            ComparisonPpi::Ppi300 => "300",
            ComparisonPpi::Ppi600 => "600",
            ComparisonPpi::Ppi1200 => "1200",
        }
    }

    /// The place in [`PPI`] a pair of pages begins at.
    fn rung(self) -> usize {
        (PPI.iter().position(|ppi| *ppi == self.ppi())).unwrap_or(USUAL)
    }
}

/// The settings of `differences.ppi`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionSettings {
    pub ppi: ComparisonPpi,
}

/// `differences.ppi`.
struct Resolution;

impl Command for Resolution {
    type Settings = ResolutionSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(RESOLUTION)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: ResolutionSettings,
    ) -> Result<NoOutput, Error> {
        cx.session().set_comparison_ppi(settings.ppi);
        Ok(NoOutput {})
    }
}

/// The Comparison Resolution options, each its text and `differences.ppi` with it.
pub(super) fn resolution_options() -> Vec<(Text, Invocation)> {
    let option = |choice: ComparisonPpi| {
        let text = match choice {
            ComparisonPpi::Auto => key("settings-auto"),
            chosen => Text::Plain(chosen.name().to_string()),
        };
        (text, run(RESOLUTION, json!({ "ppi": choice })))
    };
    ComparisonPpi::ALL.map(option).to_vec()
}

/// `differences.on.files`.
struct OnFiles;

impl Command for OnFiles {
    type Settings = DifferencesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(ON_FILES)
    }

    fn run(
        &self,
        cx: &mut RunContext<'_>,
        settings: DifferencesSettings,
    ) -> Result<NoOutput, Error> {
        let window = cx
            .window()
            .ok_or_else(|| Error::new("command.window").arg("id", ON_FILES.as_str()))?;
        cx.session().mark_files(window, settings.on);
        Ok(NoOutput {})
    }

    fn checked(&self, session: &Session, window: WindowId) -> Option<bool> {
        Some(session.files_marked(window))
    }
}

pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(Differences)?;
    r.command(DifferencesFading)?;
    r.command(Resolution)?;
    r.command(OnFiles)
}

fn key(id: &str) -> Text {
    Text::Key(TextKey::message(id))
}

fn message(id: &str, name: &'static str, value: String) -> Text {
    Text::Message {
        key: TextKey::message(id),
        args: vec![(name, value)],
    }
}

fn run(id: CommandId, settings: serde_json::Value) -> Invocation {
    Invocation {
        id: id.as_str().to_string(),
        settings,
    }
}

/// The section Differences: on the tab, and on its two files while it is in the row.
pub(crate) struct Section;

impl Panel for Section {
    fn spec(&self) -> PanelSpec {
        PanelSpec::side(DIFFERENCES).when(PanelContext::Compared)
    }

    fn content(&self, cx: &PanelView<'_>) -> Content {
        let (session, window) = (cx.session(), cx.window());
        let names = session.numbered(|name| name.unwrap_or_default().to_string());
        let files = session
            .differences_near(window)
            .map(|of| of.files())
            .into_iter();
        let legend = (files.flatten().zip(COLORS))
            .map(|(file, color)| {
                let name = names.iter().find(|(of, _)| *of == file);
                let name = name.map(|(_, name)| name.clone()).unwrap_or_default();
                let swatch = Content::Swatch {
                    color: Some(color),
                    label: Text::Plain(String::new()),
                    run: None,
                };
                let name = Content::Middle(message("differences-only", "name", name));
                Content::Row {
                    items: vec![swatch, name],
                    selected: false,
                    dimmed: false,
                    tooltip: None,
                    run: None,
                    context: None,
                    tree: None,
                    hover: None,
                    stop: None,
                }
            })
            .collect();
        // A list by itself: rows in the section's own would take it from edge to edge.
        let mut rows = vec![Content::List(legend)];
        let fading = session.start.differences_fading;
        let percent = |value: u32| message("number-percent", "value", value.to_string());
        let end = |value: u32| (percent(value), run(FADING, json!({ "percent": value })));
        rows.push(Content::Label(key("differences-fading")));
        rows.push(Content::Slider {
            label: key("differences-fading"),
            at: f64::from(fading) / 100.0,
            text: percent(fading),
            ends: [end(0), end(100)],
            run: run(FADING, json!({ "percent": fading })),
            key: "percent".to_string(),
            max: 100.0,
        });
        let on = session.files_marked(window);
        rows.push(Content::Toggle {
            label: key("differences-on-files"),
            on,
            run: run(ON_FILES, json!({ "on": !on })),
            enabled: true,
            hint: None,
        });
        let told = session.differences_told(window);
        if let Some(unmarked) = told.unmarked {
            rows.push(Content::Warning(unmarked));
        }
        if told.unsure {
            rows.push(Content::Warning(key("differences-unsure")));
        }
        if told.beyond {
            rows.push(Content::Note(key("differences-beyond")));
        }
        if let Some(ppi) = told.coarse {
            rows.push(Content::Note(message(
                "differences-ppi",
                "ppi",
                ppi.to_string(),
            )));
        }
        Content::List(rows)
    }
}

/// What the section tells of the pair of pages on the screen.
#[derive(Default)]
struct Told {
    /// Why there are no marks, where the place set by hand allows none.
    unmarked: Option<Text>,
    /// The pages may not lie as they should.
    unsure: bool,
    /// A mark lies off the page shown.
    beyond: bool,
    /// The resolution it was compared at, where [`coarse`] tells it.
    coarse: Option<u32>,
}

/// What the tab and its second file have the same.
#[derive(Clone, PartialEq)]
pub(super) struct AsFile {
    /// Without the choice made of it.
    layers: ViewLayers,
    profiles: ObjectProfiles,
    inks: Inks,
    substrate: ViewSubstrate,
    given: Option<Gift>,
    output: Option<[u8; 32]>,
    whole_media: bool,
    tilt: Tilt,
}

impl AsFile {
    fn of(view: &View) -> AsFile {
        AsFile {
            layers: ViewLayers {
                choice: Default::default(),
                ..view.layers.clone()
            },
            profiles: view.profiles,
            inks: view.inks.clone(),
            substrate: view.substrate,
            given: view.given.clone(),
            output: view.output,
            whole_media: view.whole_media,
            tilt: view.tilt,
        }
    }
}

impl Session {
    /// Whether `window` is a tab Differences and no file.
    pub fn is_differences(&self, window: WindowId) -> bool {
        self.tabs.is_differences(window)
    }

    /// The two files the tab Differences `window` is about, the first and the second; `None`: it is a
    /// file's tab.
    pub fn compared_files(&self, window: WindowId) -> Option<[WindowId; 2]> {
        self.tabs.compared(window).map(|of| of.files())
    }

    /// The tab Differences of the window `window` stands in stands in a pane.
    pub fn differences_seen(&self, window: WindowId) -> bool {
        let of = self.row(window).and_then(|row| self.tabs.differences(row));
        of.is_some_and(|of| self.is_seen(of.tab))
    }

    /// The tab Differences that is about the file `window`.
    pub(super) fn differences_of(&self, window: WindowId) -> Option<Compared<WindowId>> {
        let of = self.tabs.differences(self.row(window)?)?;
        of.files().contains(&window).then_some(of)
    }

    /// Whether `window` is the second file of the tab Differences its window shows.
    pub(crate) fn stands_for_shown(&self, window: WindowId) -> bool {
        (self.differences_of(window)).is_some_and(|of| of.second == window && self.is_shown(of.tab))
    }

    /// The file `window` is of: the second one for the tab Differences, else itself.
    pub(super) fn compared_file(&self, window: WindowId) -> WindowId {
        self.tabs.compared(window).map_or(window, |of| of.second)
    }

    /// The window a document asked for in `window` opens in. The tab Differences is no file: its
    /// second file takes the document, and is shown first, so that its opening is seen.
    pub fn opens_in(&mut self, window: WindowId) -> WindowId {
        let file = self.compared_file(window);
        if file != window {
            self.turn(file);
        }
        file
    }

    /// The files the tab Differences `window` is about, or the one `window` is a file of.
    fn differences_near(&self, window: WindowId) -> Option<Compared<WindowId>> {
        (self.tabs.compared(window)).or_else(|| self.differences_of(window))
    }

    /// Whether the section Differences shows in `window`, and its commands act there: it is the tab,
    /// or one of its two files.
    pub(crate) fn compares(&self, window: WindowId) -> bool {
        self.differences_near(window).is_some()
    }

    /// Whether `window` can have the section `spec` now, so that the menu lists it and another moved
    /// past it counts it: the sections Differences and Layers only where each shows.
    pub fn has_section(&self, spec: &PanelSpec, window: WindowId) -> bool {
        let of = |context| spec.contexts.contains(&context);
        (!of(PanelContext::Compared) || self.compares(window))
            && (!of(PanelContext::Drawing) || self.layers_aside(window))
    }

    /// The commands of the section.
    pub(super) fn of_section(id: &str) -> bool {
        [FADING, ON_FILES].iter().any(|of| of.as_str() == id)
    }

    fn mark_files(&mut self, window: WindowId, on: Option<bool>) {
        let Some(of) = self.differences_near(window) else {
            return;
        };
        let marked = &mut self.differing.on_files;
        if on.unwrap_or(!marked.contains(&of.tab)) {
            marked.insert(of.tab);
        } else {
            marked.remove(&of.tab);
        }
    }

    fn files_marked(&self, window: WindowId) -> bool {
        let of = self.differences_near(window);
        of.is_some_and(|of| self.differing.on_files.contains(&of.tab))
    }

    /// The open files in the order they were opened, each by `name` of its document's, two of one name
    /// numbered. A tab Differences is no file.
    pub fn numbered(&self, name: impl Fn(Option<&str>) -> String) -> Vec<(WindowId, String)> {
        let files = self.windows.iter().filter(|id| !self.is_differences(**id));
        let names: Vec<(WindowId, String)> = files
            .map(|id| (*id, name(self.view(*id).and_then(View::document_name))))
            .collect();
        (names.iter().enumerate())
            .map(|(at, (id, name))| {
                let same = |names: &[(WindowId, String)]| {
                    names.iter().filter(|(_, other)| other == name).count()
                };
                let title = match same(&names) {
                    1 => name.clone(),
                    _ => format!("{name}:{}", same(names.get(..=at).unwrap_or_default())),
                };
                (*id, title)
            })
            .collect()
    }

    /// Whether the command `id` is off on the tab Differences: it changes what the page
    /// looks like, or is of an extension not View's own.
    pub(super) fn off_differences(&self, id: &str) -> bool {
        CHECKS.iter().any(|first| id.starts_with(first))
            || id == super::modes::PREVIEW.as_str()
            || self.mode_entry(id).is_some()
            || self.of_another(id)
    }

    /// `window.tab.differences`: the tab about the file shown and the other one, made
    /// where the window has none, is shown, or no more; the other way with no `on`.
    fn show_differences(&mut self, window: WindowId, on: Option<bool>) {
        if on.unwrap_or(!self.differences_seen(window)) {
            self.open_differences(window);
        } else if let Some(of) = self.row(window).and_then(|row| self.tabs.differences(row)) {
            self.hide_differences(&of);
        }
    }

    fn open_differences(&mut self, window: WindowId) {
        let shown = self
            .shown_tab(window)
            .filter(|tab| !self.is_differences(*tab));
        let Some((shown, other)) = shown.zip(self.other_of(window)) else {
            return;
        };
        self.stop_blinking(shown);
        self.telling_tabs(|session| {
            let tab = session.compare(shown, other);
            if let Some(tab) = tab {
                session.turn(tab);
            }
        });
    }

    /// Makes the tab Differences of the row of `one` and `other` be about them; its number.
    fn compare(&mut self, one: WindowId, other: WindowId) -> Option<WindowId> {
        let row = self.row(one)?;
        let had = self.tabs.differences(row);
        let of = match had {
            Some(of) => self.tabs.compare(one, other, of.tab)?,
            None => {
                let tab = self.next_window();
                self.tabs.compare(one, other, tab)?
            }
        };
        if had == Some(of) {
            return Some(of.tab);
        }
        if had.is_none() {
            let second = self.views.get(&of.second)?;
            let view = self.begun_as(second).twin(second);
            self.add_tab(of.tab, of.second, view);
        }
        self.linked.links.tie(of.tab, of.second);
        self.view_goes_over(of.tab, of.second, false);
        self.take_as_file(of.tab, of.second);
        self.move_follower(of.tab, of.second, &Stand::SAME, false, true);
        Some(of.tab)
    }

    /// The tab gives its pane to the file of the two that has none, or closes it; it stays in the row.
    fn hide_differences(&mut self, of: &Compared<WindowId>) {
        self.stop_blinking(of.tab);
        let Some(file) = self.tabs.file_hidden(of.tab) else {
            self.close_pane(of.tab);
            return;
        };
        let row = self.row(of.tab);
        if self.is_shown(of.tab) {
            self.glance(file);
            if let Some(row) = row {
                self.panels_follow(row, true);
            }
            return;
        }
        self.telling_tabs(|session| {
            session.tabs.pane_to(of.tab, file);
            if let Some(row) = row {
                session.panels_follow(row, true);
            }
            session.settle_tabs();
            // Nothing is asked for it before the window has given it its area.
            session.turned = true;
            session.panes_changed();
        });
    }

    /// The tab Differences about the file `window` closes, for the file leaves it.
    pub(super) fn end_differences_of(&mut self, window: WindowId) {
        if let Some(of) = self.differences_of(window) {
            self.close_window(of.tab);
        }
    }

    pub(super) fn end_differences_in(&mut self, row: RowId) {
        if let Some(of) = self.tabs.differences(row) {
            self.close_window(of.tab);
        }
    }

    /// The tab of two files no longer linked with each other closes.
    pub(super) fn end_differences_unlinked(&mut self) {
        for row in self.rows() {
            if let Some(of) = self.tabs.differences(row)
                && self.linked.links.between(of.first, of.second).is_none()
            {
                self.close_window(of.tab);
            }
        }
    }

    /// The other of the two views, of the tab and its second file, shows the document `from` shows
    /// now: another version of the file, or its other area (`area`).
    pub(super) fn differences_go_over(&mut self, from: WindowId, area: bool) {
        let of = (self.tabs.compared(from)).or_else(|| self.differences_of(from));
        if let Some(of) = of.filter(|of| of.first != from) {
            let to = if of.tab == from { of.second } else { of.tab };
            self.view_goes_over(to, from, area);
        }
    }

    fn document_id(&self, window: WindowId) -> Option<DocumentId> {
        self.views.get(&window)?.document
    }

    fn view_goes_over(&mut self, to: WindowId, from: WindowId, area: bool) {
        let Some(id) = self
            .document_id(from)
            .filter(|id| self.document_id(to) != Some(*id))
        else {
            return;
        };
        self.stop_search(to);
        self.clear_frame(to);
        self.stop_kinds(to, |kind| {
            !matches!(kind, Kind::Opening | Kind::Making | Kind::Reload)
        });
        let asked = self.asked_before(to);
        self.release_map(to);
        self.near.remove(&to);
        if let Some(view) = self.views.get_mut(&to) {
            raise_picture(view);
            trial::drop_trial(view);
            view.in_flight = None;
            view.composing = None;
        }
        let Some((own, led)) = self.views.get(&to).zip(self.views.get(&from)) else {
            return;
        };
        let next = Next {
            id,
            name: led.name.clone().unwrap_or_default(),
            pages: led.pages,
            means: led.means,
            lines: led.lines,
            anchors: Arc::clone(&led.anchors),
            boxes: led.boxes.clone(),
            given: led.given.clone(),
            strip_closed: led.strip_closed,
            output: led.output,
            media: led.media,
            waits: None,
        };
        let crossing = Crossing {
            page: led.page,
            pages: led.pages,
            layers: led.layers.clone(),
            inks_shown: false,
        };
        let (size, whole_media, coming) = (led.size, led.whole_media, own.coming);
        // At the angle of that one: the pictures are of its document turned.
        let (upright, tilt, tilted) = (led.upright, led.tilt, led.tilted.clone());
        let Some(next) = self.next_view(to, next) else {
            return;
        };
        let next = match area {
            true => next.of_other_area(own),
            false => next.reloaded(own, crossing),
        };
        let next = View {
            coming,
            size,
            upright,
            tilt,
            tilted,
            whole_media,
            ..next
        };
        let old = self.views.insert(to, next);
        self.timing_follows(to);
        self.stay(to, old.as_ref().and_then(View::spot), None);
        if area {
            self.drop_outside(to);
        }
        self.drop_unused_with(old, Vec::<Running>::new());
        self.refresh_inks(to);
        self.relayer(to);
        self.asks_anew(to, Some(asked));
        self.tell_guests(to, |window| ifpdf_view_extension::Request::Opened {
            window,
            again: true,
        });
        self.tell_guests(to, |window| ifpdf_view_extension::Request::Frame { window });
    }

    /// Each tab Differences and its second file have the same layers, profiles, output, media, inks,
    /// angle and document: the one that differs from what they last had in common leads, both differing the
    /// file. Whether one took something.
    pub(super) fn differences_as_file(&mut self) -> bool {
        let mut changed = false;
        for row in self.rows() {
            let Some(of) = self.tabs.differences(row) else {
                continue;
            };
            // The document made anew stands in the file's view alone.
            if self.document_id(of.tab) != self.document_id(of.second) {
                self.view_goes_over(of.tab, of.second, false);
                changed = true;
            }
            let Some((tab, file)) = self.views.get(&of.tab).zip(self.views.get(&of.second)) else {
                continue;
            };
            let (tab, file) = (AsFile::of(tab), AsFile::of(file));
            let common = self.differences_common.get(&of.tab);
            if tab != file {
                changed = true;
                if common == Some(&file) {
                    self.take_as_file(of.second, of.tab);
                } else {
                    self.take_as_file(of.tab, of.second);
                }
                let now = self.views.get(&of.second).map(AsFile::of);
                self.differences_common.extend(now.map(|now| (of.tab, now)));
            } else if common != Some(&file) {
                self.differences_common.insert(of.tab, file);
            }
        }
        changed
    }

    /// `to` takes from `from` what the two have the same.
    fn take_as_file(&mut self, to: WindowId, from: WindowId) {
        let Some(led) = self.views.get(&from) else {
            return;
        };
        let new = AsFile::of(led);
        let (swatches, shades) = (led.swatches.clone(), led.shades.clone());
        let strip_closed = led.strip_closed;
        let other = |view: &View| (&view.given, view.output) != (&new.given, new.output);
        if self.views.get(&to).is_some_and(other) {
            self.draw_anew(to, |view| {
                if view.given != new.given {
                    view.strip_closed = strip_closed;
                }
                view.given.clone_from(&new.given);
                view.output = new.output;
            });
        }
        self.use_profiles(to, new.profiles);
        self.lean_as(to, from);
        let before = self.shown_inks(to);
        if let Some(view) = self.views.get_mut(&to) {
            view.layers = ViewLayers {
                choice: std::mem::take(&mut view.layers.choice),
                ..new.layers
            };
            view.inks = new.inks;
            view.whole_media = new.whole_media;
        }
        self.set_substrate(to, new.substrate);
        if let Some(view) = self.views.get_mut(&to) {
            view.swatches = swatches;
            view.shades = shades;
        }
        self.compose_if_shown_differs(to, &before);
        self.relayer(to);
    }
}

/// A block's side in pixels: 8 tiles, the level ahead's.
const SIDE: u32 = crate::prepare::PREPARE_SIDE * TILE_SIDE;
/// The resolution two pages are compared at where nothing asks for another.
const USUAL_PPI: u32 = METER_PPI[0];
/// The resolutions of the comparison: over a bound at one the pair begins again at the next.
const PPI: [u32; 5] = [1200, 600, USUAL_PPI, 150, 72];
/// The place of [`USUAL_PPI`] in [`PPI`].
const USUAL: usize = 2;
/// The least resolution two pages are compared at where the size of the artwork chooses it.
///
const LEAST_PPI: u32 = 58;
/// How far the grids of two pages may drift apart along the second one, in its pixels: the bound of the
/// crate that compares them, which refuses more.
const DRIFT: f64 = 0.25;
/// The zones compared in one job.
const ZONES: usize = 16;
const MB: u64 = 1 << 20;
/// The most bytes of the plates of a page, on a machine with memory enough ([`Session::differences_most`]):
/// a sheet of 700 × 1000 mm with ten inks takes 1,022 million at 300 ppi in the worst case.
const PLATES: u64 = 1024 * MB;

/// The most bytes on this machine ([`Session::differences_most`]).
#[derive(Clone, Copy, Debug)]
struct Most {
    /// Of the plates of a page.
    plates: u64,
    /// Of the plates of a pair of pages, their overviews counted, and of the plates of all pairs.
    pair: u64,
    /// Whether a pair over `pair` begins again at a lower resolution: for a chosen one.
    held_to: bool,
    /// Of the marks of a pair of pages.
    marks: u64,
    /// Of the marks of all pairs.
    all: u64,
}

/// The bounds before the machine's memory and the setting are asked; `unseen` also bounds the plates
/// of all pairs left in the middle, under every setting.
#[derive(Clone, Copy, Debug)]
struct Limits {
    plates: u64,
    marks: u64,
    unseen: u64,
}

/// A page as it is compared.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    document: DocumentId,
    page: usize,
    how: Drawn,
}

/// What a pair of pages is of: one of another key is another pair.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    of: [Of; 2],
    /// The place in [`PPI`] of the resolution asked for.
    from: usize,
    /// The second page is compared as its mirror image: the link's stand mirrors it.
    ///
    mirrored: bool,
    /// Where a person has set the second page on the first.
    hand: Option<Hand>,
}

impl Key {
    /// The resolutions of the two pages at the `at`-th try, the first the one asked for; none past the
    /// last.
    fn ppi(&self, at: usize) -> Option<[u32; 2]> {
        match &self.hand {
            Some(Hand {
                ppi: Chosen::Fits(ppi),
                ..
            }) => ppi.get(at).copied(),
            Some(Hand {
                ppi: Chosen::None(_),
                ..
            }) => None,
            _ => PPI.get(self.from + at).map(|ppi| [*ppi; 2]),
        }
    }

    /// Why the pair is not compared at all.
    fn unmarked(&self) -> Option<Text> {
        match self.hand.as_ref()?.ppi {
            Chosen::None(unfit) => Some(unfit.words()),
            _ => None,
        }
    }

    /// Whether the place is taken as it stands, with no search, and nothing tells how far off it can
    /// be: artwork of another size with no points, moved by hand or set by an extension.
    fn untold(&self) -> bool {
        (self.hand.as_ref())
            .is_some_and(|hand| hand.clicks.is_none() && matches!(hand.ppi, Chosen::Fits(_)))
    }
}

/// The second page on the first as a person has set it.
#[derive(Clone, Debug, PartialEq)]
struct Hand {
    /// The second page shown on the first one.
    laid: Laid,
    /// The heights of the two pages, points.
    heights: [f64; 2],
    /// How far the picture's place may lie from this one, mm: what the clicks of the points leave open;
    /// none of a place set with no points, where the picture's is taken, or of artwork of another size
    /// the place as it stands ([`Key::untold`]).
    clicks: Option<f64>,
    ppi: Chosen,
}

/// By which resolutions a place set by hand is compared.
#[derive(Clone, Debug, PartialEq)]
enum Chosen {
    /// Any: the picture finds the place near it.
    Any,
    /// Those of the two pages at which the place is good enough as it stands, the finest first.
    Fits(Vec<[u32; 2]>),
    None(Unfit),
}

/// Why no resolution is good enough.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unfit {
    /// At none do the pixels of the two pages lie on each other.
    Size,
    /// The points leave more than a pixel open.
    Points,
    /// The same, and the artwork is turned past the quarter turn by so many degrees.
    Turned(f64),
}

impl Unfit {
    fn words(self) -> Text {
        match self {
            Unfit::Size => key("differences-unmarked-size"),
            Unfit::Points => key("differences-unmarked-points"),
            Unfit::Turned(degrees) => {
                message("differences-unmarked-turned", "a", degrees_told(degrees))
            }
        }
    }
}

/// The plates of a page as they come.
#[derive(Clone)]
struct Plates {
    kept: ifpdf_view_compare::Kept,
    overview: Overview,
}

/// A pair of pages compared or being compared.
struct Couple {
    key: Key,
    /// Which of the resolutions of the key ([`Key::ppi`]) it is compared at.
    at: usize,
    sheets: [Sheet; 2],
    /// The width of the second page's own raster where its sheet is the mirror image of it.
    mirror: Option<u32>,
    inks: Vec<Pair>,
    /// Those of both pages, and the same with nothing in them, for the jobs that fill them; none
    /// before the pair is begun and once it is done.
    plates: Option<[[Arc<Plates>; 2]; 2]>,
    /// The blocks landed of each page, row by row.
    blocks: [Vec<bool>; 2],
    place: Option<Place>,
    plan: Option<Arc<Plan>>,
    /// The zones landed.
    zones: Vec<bool>,
    unlike: Option<Unlike>,
    done: Option<Done>,
}

/// The sheets of a pair, and the width of the second page's own raster where its sheet is the mirror
/// image of it.
type Sheets = ([Sheet; 2], Option<u32>);

/// How a pair of pages ended.
#[derive(Clone)]
enum Done {
    /// `None`: neither page has an ink.
    Whole(Option<Arc<Unlike>>),
    /// Over a bound of a page's size at the last resolution too.
    Large,
    Failed,
}

const SIDES: [Side; 2] = [Side::First, Side::Second];

/// What the page of `side` has of the two.
fn of<T>([first, second]: &[T; 2], side: Side) -> &T {
    match side {
        Side::First => first,
        Side::Second => second,
    }
}

fn of_mut<T>([first, second]: &mut [T; 2], side: Side) -> &mut T {
    match side {
        Side::First => first,
        Side::Second => second,
    }
}

/// What a call is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Block(Side, usize),
    Place,
    /// Zones, the first of them.
    Zones(usize),
}

struct Flight {
    /// Its job's generation.
    number: u64,
    window: WindowId,
    key: Key,
    at: usize,
    part: Part,
    zones: Vec<usize>,
}

/// What a call gives.
struct Landed {
    given: Given,
    log: CallLog,
}

enum Given {
    /// Inks the file information does not name.
    Unknown(Vec<String>),
    Block(Packed, Vec<OverviewPart>),
    Place(Box<Place>),
    Zones(Vec<ZoneUnlike>),
    /// What the crate refused.
    Fault(Fault),
}

/// Why a pair of pages is not compared as begun.
enum Trouble {
    /// Over a bound of a page's size: the next lower resolution may do.
    Large,
    /// Over the bound of the marks: the same, but the page is not too large, it differs too much.
    Marks,
    Fault(String),
}

impl From<Fault> for Trouble {
    fn from(fault: Fault) -> Trouble {
        match fault {
            Fault::TooLarge => Trouble::Large,
            fault => Trouble::Fault(fault.to_string()),
        }
    }
}

/// The pairs of pages of the session, and the calls that compare one.
pub(crate) struct Search {
    side: u32,
    limits: Limits,
    /// The pair longest unseen first.
    couples: Vec<Couple>,
    /// The documents through whose finders' store the calls draw.
    stores: Vec<DocumentId>,
    flights: Vec<Flight>,
    number: u64,
    /// The tabs Differences whose files have the marks too.
    on_files: HashSet<WindowId>,
}

impl Search {
    pub(crate) fn new() -> Search {
        Search {
            side: SIDE,
            limits: Limits {
                plates: PLATES,
                marks: 64 * MB,
                unseen: 128 * MB,
            },
            couples: Vec::new(),
            stores: Vec::new(),
            flights: Vec::new(),
            number: 0,
            on_files: HashSet::new(),
        }
    }

    /// The tab `tab` closes.
    pub(crate) fn forget(&mut self, tab: WindowId) {
        self.on_files.remove(&tab);
    }

    fn couple(&self, key: &Key) -> Option<&Couple> {
        self.couples.iter().find(|couple| couple.key == *key)
    }

    fn couple_mut(&mut self, key: &Key) -> Option<&mut Couple> {
        self.couples.iter_mut().find(|couple| couple.key == *key)
    }
}

/// What a call measured for the timing log.
pub(super) fn call_log(value: &(dyn std::any::Any + Send)) -> Option<CallLog> {
    Some(value.downcast_ref::<Landed>()?.log.clone())
}

/// Where the second page, of `size`, lies on the first as `laid`: the crate's turn puts the page's
/// corner back to the origin, the link's turns about it. Of a mirrored one the mirror image, its columns
/// told from the right, in the turn that is left.
pub(super) fn placement(laid: &Laid, size: [f64; 2]) -> Placement {
    let plain = match laid.turn.mirrored() {
        true => Laid {
            turn: laid.turn.after(Orientation::UPRIGHT.mirror()),
            shift: laid.at([size[0], 0.0]),
            ..*laid
        },
        false => *laid,
    };
    let far = plain.way(size);
    Placement {
        turn: Turn::of_quarters(plain.turn.turns()),
        shift: [
            plain.shift[0] + far[0].min(0.0),
            plain.shift[1] + far[1].min(0.0),
        ],
        ratio: plain.size,
    }
}

/// The raster of a page of `size` at `ppi`, as the engine counts it, and a mirrored one's ([`flipped`]).
fn raster_of(size: [f64; 2], ppi: u32, mirrored: bool) -> [f64; 2] {
    let [wide, high] = size.map(|side| (side * f64::from(ppi) / 72.0).round().max(1.0));
    let tile = f64::from(TILE_SIDE);
    let wide = if mirrored {
        (wide / tile).ceil() * tile
    } else {
        wide
    };
    [wide, high]
}

/// The sheet of the mirror image of `sheet`, whole tiles wide, so that its tiles are those of the page:
/// the page ends at the right edge, and at the left up to a tile's width has no ink. [`MAX_SIDE`] is
/// whole tiles, so a side within it stays so.
fn flipped(sheet: Sheet) -> Sheet {
    let (wide, high) = sheet.raster;
    let sheet = Sheet {
        raster: (wide.next_multiple_of(TILE_SIDE), high),
        ..sheet
    };
    let [width, _] = sheet.extent();
    let [a, b, c, d, e, f] = sheet.to_page;
    Sheet {
        to_page: [-a, -b, c, d, a * width + e, b * width + f],
        trim: (sheet.trim)
            .map(|[left, top, right, bottom]| [width - right, top, width - left, bottom]),
        ..sheet
    }
}

/// The resolutions of the two pages at which the second one, of `size`, lies on the first as `laid`
/// to a pixel at most with no search: for the rung `from` of [`PPI`]
/// and each below it the nearest one, from [`LEAST_PPI`] to a fifth over the rung and under the one
/// before. `open` is what the clicks of the points leave open, its pivot on the page shown.
pub(super) fn fitting(
    from: usize,
    laid: &Laid,
    size: [f64; 2],
    open: Option<&Open>,
) -> Result<Vec<[u32; 2]>, Unfit> {
    // What the clicks leave at the farthest corner of the second page, points of the first.
    let clicks = open.map_or(0.0, |open| {
        let [wide, high] = size;
        let corners = [[0.0, 0.0], [wide, 0.0], [0.0, high], size];
        let far = corners.into_iter().map(|corner| {
            let [x, y] = laid.at(corner);
            (x - open.pivot[0]).hypot(y - open.pivot[1])
        });
        open.at + open.by * far.fold(0.0, f64::max)
    });
    // The second page's resolution where the grids lie on each other, and how far all is off then, in
    // pixels of the first.
    let off = |ppi: u32| {
        let second = (laid.size * f64::from(ppi)).round();
        if second < 1.0 {
            return None;
        }
        let other = second as u32;
        let raster = raster_of(size, other, laid.turn.mirrored());
        let drift = (laid.size * f64::from(ppi) / second - 1.0).abs() * raster[0].max(raster[1]);
        if drift > DRIFT {
            return None;
        }
        let pixels = |points: f64| points * f64::from(ppi) / 72.0;
        let place = placement(laid, raster.map(|side| side * 72.0 / second));
        let left = place.shift.map(|along| {
            let along = pixels(along);
            (along - along.round()).abs()
        });
        Some((other, pixels(clicks) + left[0].max(left[1]) + drift))
    };
    let most = f64::from(Settings::default().tolerance);
    let mut found: Vec<[u32; 2]> = Vec::new();
    let mut unfit = Unfit::Size;
    let loose = (open.and_then(|open| open.turned)).map_or(Unfit::Points, Unfit::Turned);
    for rung in PPI.get(from..).unwrap_or_default() {
        let under = found.last().map_or(u32::MAX, |[ppi, _]| *ppi);
        let near = (0..*rung).flat_map(|far| [Some(rung + far), rung.checked_sub(far)]);
        let near = near
            .flatten()
            .filter(|ppi| (LEAST_PPI..=rung + rung / 5).contains(ppi) && *ppi < under);
        let fits = near
            .filter_map(|ppi| Some((ppi, off(ppi)?)))
            .find_map(|(ppi, (other, off))| {
                unfit = loose;
                (off <= most).then_some([ppi, other])
            });
        match fits {
            Some(fits) => found.push(fits),
            // The next rung asks no others.
            None => break,
        }
    }
    if found.is_empty() {
        Err(unfit)
    } else {
        Ok(found)
    }
}

/// The place of a page set by hand, as [`Hand`] tells it, of the two rasters in `sheets`: the engine
/// stands a page on the bottom row of its raster, whose height is whole pixels.
fn placed(hand: &Hand, sheets: &[Sheet; 2]) -> Placement {
    let [first, second] = sheets.each_ref().map(Sheet::extent);
    let corners = [first[1] - hand.heights[0], second[1] - hand.heights[1]];
    let laid = hand.laid.on_pages([0.0, corners[0]], [0.0, corners[1]]);
    placement(&laid, second)
}

/// The place of two pages a person has set as `placement`: as it stands where the resolutions were
/// chosen for it, else the picture's near it, but where that lies farther off than the clicks of the
/// points can be: then a person has aligned on artwork that was moved, and sees that (17).
fn place_by_hand(
    placement: Placement,
    hand: &Hand,
    find: &dyn Fn(&Want) -> Result<Option<Place>, Fault>,
) -> Result<Option<Place>, Fault> {
    let want = |exact: Option<Trust>| Want::Hand { placement, exact };
    let exact = want(Some(Trust::Sure));
    if hand.ppi != Chosen::Any {
        return find(&exact);
    }
    let near = find(&want(None))?;
    let moved = near.as_ref().and_then(|place| place.moved);
    match moved.zip(hand.clicks) {
        Some((moved, clicks)) if moved > clicks => find(&exact),
        _ => Ok(near),
    }
}

/// The matrix that undoes `[a, b, c, d, e, f]`; none of one that flattens the page.
fn undone([a, b, c, d, e, f]: [f64; 6]) -> Option<[f64; 6]> {
    let whole = a * d - b * c;
    (whole != 0.0 && whole.is_finite()).then(|| {
        let [a, b, c, d] = [d / whole, -b / whole, -c / whole, a / whole];
        [a, b, c, d, -(a * e + c * f), -(b * e + d * f)]
    })
}

/// The pairs of the inks of one name, one a file has alone with nothing.
fn pairs([first, second]: [&[Ink]; 2]) -> Vec<Pair> {
    let place = |of: &[Ink], name: &str| of.iter().position(|ink| ink.name == name);
    let own = (first.iter().enumerate())
        .filter_map(|(at, ink)| Pair::new(Some(at), place(second, &ink.name)));
    let alone = (second.iter().enumerate())
        .filter(|(_, ink)| place(first, &ink.name).is_none())
        .filter_map(|(at, _)| Pair::new(None, Some(at)));
    own.chain(alone).collect()
}

/// The zones of the next job, in no order: of those not `landed` and not `flown` the [`ZONES`] nearest by
/// `far`, all of them where they are fewer.
pub(super) fn nearest<'a>(
    landed: &[bool],
    flown: impl Iterator<Item = &'a usize>,
    far: impl Fn(usize) -> u64,
) -> Vec<usize> {
    let mut flies = vec![false; landed.len()];
    for zone in flown {
        if let Some(flies) = flies.get_mut(*zone) {
            *flies = true;
        }
    }
    // On the window's thread, up to three times a poll, of up to 65,536 zones: the distance of each once,
    // and no sort.
    let mut left: Vec<(u64, usize)> = (landed.iter().zip(&flies).enumerate())
        .filter(|(_, (landed, flies))| !**landed && !**flies)
        .map(|(zone, _)| (far(zone), zone))
        .collect();
    if left.len() > ZONES {
        left.select_nth_unstable(ZONES - 1);
        left.truncate(ZONES);
    }
    left.into_iter().map(|(_, zone)| zone).collect()
}

/// The resolution the section tells of a pair asked for at the place `from` of [`PPI`] and compared at
/// `ppi`: one under [`USUAL_PPI`] or under the one asked for.
pub(super) fn coarse(from: usize, ppi: u32) -> Option<u32> {
    let asked = PPI.get(from).copied().unwrap_or(USUAL_PPI);
    (ppi < USUAL_PPI || ppi < asked).then_some(ppi)
}

/// The plates of a pair of pages, for [`plates_go`].
#[derive(Clone, Copy)]
pub(super) struct Held {
    pub plates: u64,
    /// A tab has its marks.
    pub shown: bool,
    /// The pair compared now.
    pub searched: bool,
}

/// The `pairs` whose plates go, by their places: the pairs shown are the last, the others stand
/// longest unseen first. One is spared: the one searched, or the last where a tab shows it, or
/// where none `shows` a pair and it `stays`. Of the others those not shown have at most `unseen`
/// bytes together, and all pairs at most `all`; the pairs not shown go first.
pub(super) fn plates_go(
    pairs: &[Held],
    shows: bool,
    stays: bool,
    [unseen, all]: [u64; 2],
) -> Vec<usize> {
    let last = || {
        let last = pairs.iter().enumerate().next_back();
        last.filter(|(_, pair)| pair.shown || (!shows && stays))
            .map(|(at, _)| at)
    };
    let spared = (pairs.iter().position(|pair| pair.searched)).or_else(last);
    let others = |shown: bool| {
        let pairs = pairs.iter().copied().enumerate();
        pairs
            .filter(move |(at, pair)| Some(*at) != spared && pair.shown == shown && pair.plates > 0)
    };
    let mut held: u64 = pairs.iter().map(|pair| pair.plates).sum();
    let mut hidden: u64 = others(false).map(|(_, pair)| pair.plates).sum();
    let mut gone = Vec::new();
    for (at, pair) in others(false) {
        if hidden > unseen || held > all {
            (hidden, held) = (hidden - pair.plates, held - pair.plates);
            gone.push(at);
        }
    }
    for (at, pair) in others(true) {
        if held > all {
            held -= pair.plates;
            gone.push(at);
        }
    }
    gone
}

fn count(raster: (u32, u32), side: u32) -> usize {
    raster.0.div_ceil(side) as usize * raster.1.div_ceil(side) as usize
}

impl Couple {
    fn new(key: Key) -> Couple {
        let sheet = || Sheet {
            raster: (0, 0),
            ppi: 0,
            to_page: [0.0; 6],
            trim: None,
            inks: Vec::new(),
        };
        Couple {
            at: 0,
            key,
            sheets: [sheet(), sheet()],
            mirror: None,
            inks: Vec::new(),
            plates: None,
            blocks: [Vec::new(), Vec::new()],
            place: None,
            plan: None,
            zones: Vec::new(),
            unlike: None,
            done: None,
        }
    }

    /// Begins the comparison of `sheets`, the second the mirror image of a raster as wide as `mirror`,
    /// whatever came before: nothing of them is there yet.
    fn begin(&mut self, (sheets, mirror): Sheets, side: u32, most: Most) -> Result<(), Trouble> {
        self.inks = pairs([&sheets[0].inks, &sheets[1].inks]);
        let ppi = sheets[0].ppi;
        let common: Vec<[usize; 2]> = (self.inks.iter())
            .filter_map(|pair| Some([pair.first()?, pair.second()?]))
            .collect();
        let begun = |side: Side| -> Result<Arc<Plates>, Trouble> {
            let sheet = of(&sheets, side);
            let plates: Vec<usize> = common.iter().map(|pair| *of(pair, side)).collect();
            Ok(Arc::new(Plates {
                kept: ifpdf_view_compare::Kept::new(sheet.raster, sheet.inks.len(), most.plates)?,
                overview: Overview::new(sheet, ppi, &plates)?,
            }))
        };
        let empty = [begun(Side::First)?, begun(Side::Second)?];
        let filled = empty.each_ref().map(|page| Arc::new(Plates::clone(page)));
        self.blocks = SIDES.map(|page| vec![false; count(of(&sheets, page).raster, side)]);
        self.plates = Some([filled, empty]);
        self.sheets = sheets;
        self.mirror = mirror;
        Ok(())
    }

    /// The width of the own raster of the page of `side` where its sheet is the mirror image of it.
    fn mirror(&self, side: Side) -> Option<u32> {
        self.mirror.filter(|_| side == Side::Second)
    }

    /// The place on the sheet of `side` that lies at the parts `across` and `down` of its page.
    fn on_sheet(&self, side: Side, [across, down]: [f64; 2]) -> (f64, f64) {
        let (wide, high) = of(&self.sheets, side).raster;
        let x = match self.mirror(side) {
            Some(own) => f64::from(wide) - f64::from(own) * across,
            None => f64::from(wide) * across,
        };
        (x, f64::from(high) * down)
    }

    fn bytes(&self) -> [u64; 2] {
        let plates = self.plates.as_ref().map_or(0, |[filled, _]| {
            let held = |page: &Arc<Plates>| page.kept.held() + page.overview.held();
            filled.iter().map(held).sum()
        });
        let marks = match &self.done {
            Some(Done::Whole(Some(marks))) => marks.held(),
            _ => self.unlike.as_ref().map_or(0, Unlike::held),
        };
        [plates, marks]
    }

    /// The shares of the blocks and the zones landed, in percent, 99 at most.
    fn percent(&self) -> u32 {
        let landed = |of: &[bool]| of.iter().filter(|landed| **landed).count();
        let blocks: usize = self.blocks.iter().map(|of| landed(of)).sum();
        let all = self.blocks.iter().map(Vec::len).sum::<usize>().max(1);
        // The zones are fast beside the plates.
        let zones = landed(&self.zones) * 10 / self.zones.len().max(1);
        u32::try_from(blocks * 90 / all + zones).map_or(99, |part| part.min(99))
    }

    /// Whether the second page may lie elsewhere on the first than it was compared: the place is in
    /// doubt, or the picture took up a move of the artwork that the marks do not tell.
    fn unsure(&self) -> bool {
        let far = |mm: Option<f64>| mm.is_some_and(|mm| mm > FAR);
        (self.place.as_ref()).is_some_and(|place| {
            matches!(place.trust, Trust::Doubtful { .. }) || far(place.shifted) || far(place.moved)
        })
    }

    /// The first page with a block to come; both whole: `None`.
    fn page(&self) -> Option<Side> {
        let left = |side: &Side| of(&self.blocks, *side).contains(&false);
        SIDES.into_iter().find(left)
    }

    /// The resolutions its pages are compared at.
    fn ppi(&self) -> [u32; 2] {
        self.key.ppi(self.at).unwrap_or([72; 2])
    }

    /// Takes what `part` gave. `Ok(true)`: the pair is done.
    fn land(
        &mut self,
        part: Part,
        zones: &[usize],
        given: Given,
        most: Most,
    ) -> Result<bool, Trouble> {
        match (part, given) {
            (Part::Block(page, block), Given::Block(packed, parts)) => {
                let blocks = of_mut(&mut self.blocks, page);
                let landed = blocks.get_mut(block);
                let Some(landed) = landed.filter(|landed| !**landed) else {
                    return Ok(false);
                };
                let Some([filled, _]) = &mut self.plates else {
                    return Ok(false);
                };
                let plates = Arc::make_mut(of_mut(filled, page));
                plates.kept.put(packed)?;
                for part in parts {
                    plates.overview.put(part)?;
                }
                *landed = true;
                if !blocks.contains(&false) && !plates.kept.whole() {
                    return Err(Fault::Tile.into());
                }
                if most.held_to && self.bytes()[0] > most.pair {
                    return Err(Trouble::Large);
                }
                Ok(false)
            }
            (Part::Place, Given::Place(place)) => {
                let mode = Mode::Inks(self.inks.clone());
                let [first, second] = &self.sheets;
                let plan = Plan::new(first, second, mode, place.placement, &Settings::default())?;
                self.zones = vec![false; plan.zones()];
                self.unlike = Some(Unlike::new(&plan, most.marks));
                self.plan = Some(Arc::new(plan));
                self.place = Some(*place);
                Ok(false)
            }
            (Part::Zones(_), Given::Zones(found)) => {
                let Some(unlike) = &mut self.unlike else {
                    return Ok(false);
                };
                for (zone, found) in zones.iter().zip(found) {
                    if let Some(landed) = self.zones.get_mut(*zone).filter(|landed| !**landed) {
                        unlike.put(found).map_err(|fault| match fault {
                            Fault::TooLarge => Trouble::Marks,
                            fault => fault.into(),
                        })?;
                        *landed = true;
                    }
                }
                Ok(!self.zones.contains(&false))
            }
            (_, Given::Fault(fault)) => Err(fault.into()),
            _ => Ok(false),
        }
    }

    /// Begins again at the `at`-th of its resolutions; the pair as it was.
    fn anew(&mut self, at: usize) -> Couple {
        let fresh = Couple::new(self.key.clone());
        std::mem::replace(self, Couple { at, ..fresh })
    }

    /// Ends the pair; what is held for its search, for a thread of its own to drop.
    fn end(&mut self, done: Done) -> impl Send + 'static {
        self.done = Some(done);
        self.zones = Vec::new();
        (self.plates.take(), self.unlike.take(), self.plan.take())
    }
}

/// The rows of a tile `wide` across, each from the right, in a tile of full width: the columns it lacks
/// are empty, at the left.
fn reversed(samples: &[u8], wide: u32) -> Vec<u8> {
    let lacks = (TILE_SIDE.saturating_sub(wide)) as usize;
    let mut rows = Vec::with_capacity(samples.len() + lacks * samples.len() / wide.max(1) as usize);
    for row in samples.chunks_exact(wide.max(1) as usize) {
        rows.resize(rows.len() + lacks, 0);
        rows.extend(row.iter().rev());
    }
    rows
}

/// The plates of a block as the crate has them: `sheet`'s inks in their order, one a tile lacks
/// empty; where it is the mirror image of a raster as wide as `mirror`, the tiles of that one reversed.
fn packed(
    tiles: &[ifpdf_view_drawing::Tile],
    sheet: &Sheet,
    mirror: Option<u32>,
    plates: &Plates,
) -> Result<Given, Fault> {
    let known = |name: &String| sheet.inks.iter().any(|ink| ink.name == *name);
    let mut unknown: Vec<String> = (tiles.iter().flat_map(|tile| &tile.plates))
        .map(|plate| plate.name.clone())
        .filter(|name| !known(name))
        .collect();
    if !unknown.is_empty() {
        unknown.sort();
        unknown.dedup();
        return Ok(Given::Unknown(unknown));
    }
    let empty = vec![0; (TILE_SIDE * TILE_SIDE) as usize];
    let own = (mirror.unwrap_or(sheet.raster.0), sheet.raster.1);
    let mut drawn = Vec::with_capacity(tiles.len());
    for tile in tiles {
        let region = tile.region;
        let at = (region.x / TILE_SIDE, region.y / TILE_SIDE);
        let whole = (at.0 * TILE_SIDE, at.1 * TILE_SIDE) == (region.x, region.y);
        if !whole || tile_size(own, at) != Some((region.width, region.height)) {
            return Err(Fault::Tile);
        }
        let at = match mirror {
            Some(wide) => (wide.div_ceil(TILE_SIDE) - 1 - at.0, at.1),
            None => at,
        };
        let (wide, high) = tile_size(sheet.raster, at).ok_or(Fault::Tile)?;
        let nothing = empty.get(..(wide * high) as usize).unwrap_or_default();
        let of = |ink: &Ink| {
            let plate = tile.plates.iter().find(|plate| plate.name == ink.name);
            match plate {
                Some(plate) if mirror.is_some() => {
                    Cow::Owned(reversed(&plate.samples, region.width))
                }
                Some(plate) => Cow::Borrowed(&plate.samples[..]),
                None => Cow::Borrowed(nothing),
            }
        };
        drawn.push((at, sheet.inks.iter().map(of).collect::<Vec<_>>()));
    }
    let given: Vec<Tile> = (drawn.iter())
        .map(|(at, plates)| Tile {
            at: *at,
            plates: plates.iter().map(|plate| &plate[..]).collect(),
        })
        .collect();
    let parts = given.iter().map(|tile| plates.overview.part(tile));
    let parts = parts.collect::<Result<Vec<_>, _>>()?;
    Ok(Given::Block(plates.kept.pack(&given)?, parts))
}

impl Session {
    /// The stored Comparison Resolution.
    pub fn comparison_ppi(&self) -> ComparisonPpi {
        ComparisonPpi::of(self.start.differences_ppi)
    }

    /// `differences.ppi`.
    fn set_comparison_ppi(&mut self, choice: ComparisonPpi) {
        if choice == self.comparison_ppi() {
            return;
        }
        // From Auto to 300 the key stays: a call of before would count as in flight for the new pair.
        self.stop_differences();
        self.set_application(|arrangement| arrangement.differences_ppi = choice.ppi());
        // A pair lowered, failed or left in the middle under the bounds of before is compared anew.
        let anew =
            |couple: &mut Couple| !(matches!(couple.done, Some(Done::Whole(_))) && couple.at == 0);
        let couples: Vec<Couple> = self.differing.couples.extract_if(.., anew).collect();
        self.drop_couples(couples);
    }

    /// The key of the pages the tab Differences `tab` compares; none where one file has no page for
    /// the other's.
    fn differences_key(&self, tab: WindowId) -> Option<Key> {
        let of = self.tabs.compared(tab)?;
        let links = &self.linked.links;
        if of.files().iter().any(|file| links.missing(*file).is_some()) {
            return None;
        }
        let seen = |view: &View| {
            Some(Of {
                document: view.document?,
                page: view.page,
                how: view.compared_as(),
            })
        };
        let [first, second] = [of.first, tab].map(|window| self.views.get(&window));
        let (first, second) = (first?, second?);
        let hand = match links.by_hand(of.first, of.second) {
            Some(stand) => {
                let corners = [of.first, tab].map(|window| self.crop_corner(window));
                let laid = stand.laid().on_pages(corners[0], corners[1]);
                let open = self.linked.points.between(of.first, of.second);
                let open = open.map(|points| points.open().on_page(corners[0]));
                let size = second.size?;
                let turned = open.is_some_and(|open| open.turned.is_some());
                let ppi = if one_scale(laid.size, 1.0, ONE_SCALE) && !turned {
                    Chosen::Any
                } else {
                    match fitting(self.comparison_ppi().rung(), &laid, size, open.as_ref()) {
                        Ok(ppi) => Chosen::Fits(ppi),
                        Err(unfit) => Chosen::None(unfit),
                    }
                };
                Some(Hand {
                    laid,
                    heights: [first.size?[1], size[1]],
                    clicks: open.map(|open| open.clicks / MM),
                    ppi,
                })
            }
            None => None,
        };
        Some(Key {
            of: [seen(first)?, seen(second)?],
            from: self.comparison_ppi().rung(),
            mirrored: (links.between(of.first, of.second))
                .is_some_and(|stand| stand.turn.mirrored()),
            hand,
        })
    }

    /// The tab Differences whose marks `window` has, and which of the two pages is its own: it is that
    /// tab, or one of its files with the switch on and nothing of its own over the page,
    /// a check that finds places, a mode or a repeat.
    fn marked_by(&self, window: WindowId) -> Option<(WindowId, Side)> {
        if self.is_differences(window) {
            return Some((window, Side::Second));
        }
        let of = self.differences_of(window)?;
        let view = self.views.get(&window)?;
        let finds = view.check.is_some_and(|id| {
            let mut checks = self.checks.iter().map(|check| check.spec());
            checks.any(|spec| spec.id == id && spec.group == CheckGroup::Find)
        });
        let own = finds || view.mode != crate::Mode::Preview || view.repeats();
        let side = match of.first == window {
            true => Side::First,
            false => Side::Second,
        };
        (!own && self.differing.on_files.contains(&of.tab)).then_some((of.tab, side))
    }

    /// The tabs in panes that have the marks of the tab Differences `tab`.
    fn marked_panes(&self, tab: WindowId) -> impl Iterator<Item = WindowId> {
        let panes = self.panes(tab).iter().copied();
        panes.filter(move |pane| self.marked_by(*pane).is_some_and(|(by, _)| by == tab))
    }

    /// The marks of a comparison over the page `window` shows, once its pair of pages is whole, and
    /// the artwork faded around them.
    pub(super) fn differences_marking(&self, window: WindowId) -> Option<Marking> {
        let (tab, side) = self.marked_by(window)?;
        let key = self.differences_key(tab)?;
        let view = self.views.get(&window)?;
        let page = of(&key.of, side);
        // A link moves its views one after the other.
        if (view.document, view.page) != (Some(page.document), page.page) {
            return None;
        }
        let couple = self.differing.couple(&key)?;
        let Some(Done::Whole(Some(unlike))) = &couple.done else {
            return None;
        };
        let marks = Marks::Differ(Differ {
            unlike: Arc::clone(unlike),
            side,
            shown: self.pairs_shown(tab, couple),
            ppi: *of(&couple.ppi(), side),
            mirror: (couple.mirror(side)).map(|_| of(&couple.sheets, side).raster.0),
            grow: (GROW * view.area.scale).round().max(1.0) as u32,
        });
        let mut colors = [None; 256];
        for (place, color) in colors.iter_mut().skip(1).zip(COLORS) {
            *place = Some(color);
        }
        let artwork = 100_u32.saturating_sub(self.start.differences_fading);
        let look = Look::table(colors, u8::try_from(artwork).unwrap_or(100));
        Some(Marking { marks, look })
    }

    /// Which pairs of `couple` are shown: an ink of the second file by the inks of `tab`, one of the
    /// first alone by the first file's.
    fn pairs_shown(&self, tab: WindowId, couple: &Couple) -> Vec<bool> {
        let first = self.tabs.compared(tab).map(|of| of.first);
        let shown = |window: Option<WindowId>, side: Side, at: usize| {
            let view = window.and_then(|window| self.views.get(&window));
            let ink = of(&couple.sheets, side).inks.get(at);
            (view.zip(ink)).is_some_and(|(view, ink)| view.inks.is_shown(&ink.name))
        };
        (couple.inks.iter())
            .map(|pair| match (pair.first(), pair.second()) {
                (_, Some(at)) => shown(Some(tab), Side::Second, at),
                (Some(at), None) => shown(first, Side::First, at),
                (None, None) => false,
            })
            .collect()
    }

    /// The comparison in the status line: that it is looked for, that it failed, or that
    /// the inks shown do not differ. None where the marks tell, or where nothing is compared.
    pub fn differences_status(&self, window: WindowId) -> Option<Text> {
        let (tab, side) = self.marked_by(window)?;
        let pages = self.differences_key(tab)?;
        if let Some(unmarked) = pages.unmarked() {
            return Some(unmarked);
        }
        let couple = self.differing.couple(&pages);
        let looking = |far: u32| message("status-differences-looking", "n", far.to_string());
        match couple.map(|couple| (couple, &couple.done)) {
            None => Some(looking(0)),
            Some((couple, None)) => Some(looking(couple.percent())),
            Some((_, Some(Done::Large))) => Some(key("status-differences-large")),
            Some((_, Some(Done::Failed))) => Some(key("status-differences-failed")),
            Some((_, Some(Done::Whole(None)))) => Some(key("status-differences-none")),
            Some((couple, Some(Done::Whole(Some(unlike))))) => {
                let shown = self.pairs_shown(tab, couple);
                let none = !unlike.any(Some(side), &shown) && !unlike.beyond(side, &shown);
                none.then(|| key("status-differences-none"))
            }
        }
    }

    /// What the section says of the pages where `window` has their marks.
    fn differences_told(&self, window: WindowId) -> Told {
        let told = || {
            let (tab, side) = self.marked_by(window)?;
            let pages = self.differences_key(tab)?;
            if let Some(unmarked) = pages.unmarked() {
                return Some(Told {
                    unmarked: Some(unmarked),
                    ..Told::default()
                });
            }
            let couple = self.differing.couple(&pages)?;
            let Some(Done::Whole(unlike)) = &couple.done else {
                return None;
            };
            let shown = self.pairs_shown(tab, couple);
            Some(Told {
                unmarked: None,
                unsure: couple.unsure() || pages.untold(),
                beyond: (unlike.as_ref()).is_some_and(|unlike| unlike.beyond(side, &shown)),
                coarse: coarse(couple.key.from, couple.ppi()[0]),
            })
        };
        told().unwrap_or_default()
    }

    /// Whether `tab` is a tab Differences whose pages are to be compared yet: a tab with its marks is
    /// seen and not stopped, both pages have their size and their file information read or failed, for
    /// before it their inks are not known.
    pub(crate) fn differences_due(&self, tab: WindowId) -> bool {
        let Some(of) = self.tabs.compared(tab) else {
            return false;
        };
        let ready = |window: WindowId| {
            self.views.get(&window).is_some_and(|view| {
                let info = view.document.and_then(|id| self.info.get(&id));
                view.size.is_some()
                    && !view.stands_still()
                    && !matches!(info, None | Some(InfoState::Reading))
            })
        };
        let stopped = |window: WindowId| {
            let view = self.views.get(&window);
            view.is_none_or(|view| matches!(view.state, DrawState::Stopped))
        };
        let mut seen = self.marked_panes(tab).peekable();
        seen.peek().is_some()
            && !seen.any(stopped)
            && [of.first, tab].into_iter().all(ready)
            && self.differences_key(tab).is_some_and(|key| {
                key.unmarked().is_none()
                    && (self.differing.couple(&key)).is_none_or(|couple| couple.done.is_none())
            })
    }

    /// The tab compared next: that of the front window's.
    fn differences_next(&self) -> Option<WindowId> {
        let due = (self.windows.iter().copied()).filter(|window| self.differences_due(*window));
        due.max_by_key(|window| self.front_place(*window))
    }

    pub(super) fn front_place(&self, window: WindowId) -> Option<usize> {
        self.front.iter().position(|front| *front == window)
    }

    /// Whether a comparison goes before the check of the total coverage in `window`: the one of the
    /// front window goes first, never both at once.
    pub(super) fn differences_before(&self, window: WindowId) -> bool {
        self.differences_flying()
            || (self.differences_next())
                .is_some_and(|tab| self.front_place(tab) > self.front_place(window))
    }

    pub(crate) fn differences_flying(&self) -> bool {
        !self.differing.flights.is_empty()
    }

    /// Whether the work after a comparison waits for it.
    pub(crate) fn differences_waited(&self) -> bool {
        self.differences_flying() || self.differences_next().is_some()
    }

    /// Lets go and stops every call of a comparison: what it was to do is asked again at the next
    /// rest.
    pub(crate) fn stop_differences(&mut self) {
        let mut windows: Vec<WindowId> = Vec::new();
        for flight in std::mem::take(&mut self.differing.flights) {
            if !windows.contains(&flight.window) {
                windows.push(flight.window);
            }
        }
        for window in windows {
            self.stop_jobs(window, Some(Kind::Differences));
        }
    }

    /// What is held of documents no window shows goes.
    pub(crate) fn differences_left_behind(&mut self) {
        let documents = &self.documents;
        let gone = |key: &Key| {
            key.of
                .iter()
                .any(|of| !documents.contains_key(&of.document))
        };
        let held = &mut self.differing;
        held.flights.retain(|flight| !gone(&flight.key));
        let couples: Vec<Couple> =
            (held.couples.extract_if(.., |couple| gone(&couple.key))).collect();
        held.stores.retain(|id| documents.contains_key(id));
        self.drop_couples(couples);
    }

    /// Rising memory pressure: the calls and the pairs no tab shows go; the finders' stores went. A pair
    /// shown waits with its plates until the pressure falls, but where a chosen resolution gave it more
    /// than Auto's bound it may be the pressure itself: it begins again at the next lower one.
    pub(crate) fn differences_pressed(&mut self) {
        self.stop_differences();
        let shown = self.differences_shown();
        let hidden = |couple: &mut Couple| {
            !matches!(couple.done, Some(Done::Large | Done::Failed)) && !shown.contains(&couple.key)
        };
        let couples: Vec<Couple> = self.differing.couples.extract_if(.., hidden).collect();
        self.differences_leave_stores(None);
        self.drop_couples(couples);
        if self.comparison_ppi() == ComparisonPpi::Auto {
            return;
        }
        let most = 2 * self.differences_plates();
        let over = |couple: &&mut Couple| {
            couple.done.is_none() && couple.bytes()[0] > most && couple.at + 1 < PPI.len()
        };
        let lower = |couple: &mut Couple| couple.anew(couple.at + 1);
        let old = (self.differing.couples.iter_mut().filter(over)).map(lower);
        let old: Vec<Couple> = old.collect();
        self.drop_couples(old);
    }

    /// The bytes of the plates of a search at a chosen resolution, which share the memory of the tiles;
    /// 0 under Auto.
    pub(crate) fn differences_beside_tiles(&self) -> u64 {
        if self.comparison_ppi() == ComparisonPpi::Auto {
            return 0;
        }
        let couples = self.differing.couples.iter();
        couples.map(|couple| couple.bytes()[0]).sum()
    }

    /// The bytes of the plates and the marks held.
    pub(crate) fn differences_bytes(&self) -> u64 {
        let couples = self.differing.couples.iter();
        couples.flat_map(Couple::bytes).sum()
    }

    fn drop_couples(&self, couples: Vec<Couple>) {
        if !couples.is_empty() {
            self.drop_and_reclaim(couples, true);
        }
    }

    /// The comparison draws through no finders' store more but that of `but`.
    fn differences_leave_stores(&mut self, but: Option<DocumentId>) {
        let left = |id: &mut DocumentId| Some(*id) != but;
        let stores: Vec<DocumentId> = self.differing.stores.extract_if(.., left).collect();
        for id in stores {
            self.leave_store(id, User::Compare);
        }
    }

    /// The keys of the pairs of pages whose marks a tab in a pane has.
    fn differences_shown(&self) -> Vec<Key> {
        let rows = self.rows().into_iter();
        let tabs = rows.filter_map(|row| Some(self.tabs.differences(row)?.tab));
        let seen = tabs.filter(|tab| self.marked_panes(*tab).next().is_some());
        seen.filter_map(|tab| self.differences_key(tab)).collect()
    }

    /// Before the calls start: those no tab needs any more are let go, and the pairs of pages are
    /// kept within their bound.
    pub(crate) fn settle_differences(&mut self) {
        if self.differing.couples.is_empty() {
            return;
        }
        let needed = |flight: &Flight| {
            self.differences_due(flight.window)
                && self.differences_key(flight.window).as_ref() == Some(&flight.key)
        };
        if !self.differing.flights.iter().all(needed) {
            self.stop_differences();
        }
        let shown = self.differences_shown();
        // The pairs shown are the last seen.
        (self.differing.couples).sort_by_key(|couple| shown.contains(&couple.key));
        let mut gone = self.settle_plates(&shown);
        let most = self.differences_most().all;
        let couples = &mut self.differing.couples;
        let mut held: u64 = couples.iter().map(|couple| couple.bytes()[1]).sum();
        while held > most
            && let Some(at) = (couples.iter())
                .position(|couple| !shown.contains(&couple.key) && couple.bytes()[1] > 0)
        {
            let couple = couples.remove(at);
            held -= couple.bytes()[1];
            gone.push(couple);
        }
        if !self.differences_waited() {
            self.differences_leave_stores(None);
        }
        self.drop_couples(gone);
    }

    /// Keeps the plates of all pairs of pages within their bounds ([`plates_go`]); the pairs let go. A
    /// pair shown begins anew when its turn comes.
    fn settle_plates(&mut self, shown: &[Key]) -> Vec<Couple> {
        let searched = (self.differences_next()).and_then(|tab| self.differences_key(tab));
        let couples = &self.differing.couples;
        let held = |couple: &Couple| Held {
            plates: couple.bytes()[0],
            shown: shown.contains(&couple.key),
            searched: searched.as_ref() == Some(&couple.key),
        };
        let pairs: Vec<Held> = couples.iter().map(held).collect();
        let stays = self.pressure == Pressure::Normal
            && couples
                .last()
                .is_some_and(|last| self.still_compared(&last.key));
        let most = [self.differing.limits.unseen, self.differences_most().pair];
        let places = plates_go(&pairs, !shown.is_empty(), stays, most);
        let begins_anew = |(at, pair): (usize, &Held)| pair.shown && places.contains(&at);
        if pairs.iter().enumerate().any(begins_anew) {
            self.stop_differences();
        }
        let mut gone = Vec::new();
        let couples = std::mem::take(&mut self.differing.couples);
        for (at, mut couple) in couples.into_iter().enumerate() {
            if places.contains(&at) {
                if !shown.contains(&couple.key) {
                    gone.push(couple);
                    continue;
                }
                gone.push(couple.anew(couple.at));
            }
            self.differing.couples.push(couple);
        }
        gone
    }

    /// Whether a tab Differences compares the two documents of `key`, whatever it shows now.
    fn still_compared(&self, key: &Key) -> bool {
        let documents = key.of.each_ref().map(|of| Some(of.document));
        self.windows.iter().any(|tab| {
            (self.tabs.compared(*tab))
                .is_some_and(|of| [of.first, *tab].map(|file| self.document_id(file)) == documents)
        })
    }

    /// When the loop wakes for a comparison: at the session's rest while one is due, where the last
    /// poll, at `polled`, came before it.
    pub(crate) fn differences_wake(&self, polled: Instant) -> Option<Instant> {
        (self.session_rest()).filter(|at| *at > polled && self.differences_next().is_some())
    }

    /// Whether a call may start now: all that a search waits for but the comparison itself, of whose
    /// calls, the stopped ones that still run counted, the level ahead's number run at once.
    fn differences_may(&self) -> bool {
        let calls = (self.running.iter()).filter(|job| job.kind == Kind::Differences);
        calls.count() < self.prepare_n()
            && self.at_last(|kind| kind != Kind::Differences)
            && !self.level_comes()
    }

    /// Starts the calls of a comparison that may start.
    pub(crate) fn schedule_differences(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        while let Some(tab) = self.differences_next()
            && let Some(key) = self.differences_key(tab)
            && (self.differing.flights.iter()).all(|flight| flight.key == key)
            && !(self.check_before(tab))
            && self.differences_may()
        {
            match self.compare_on(tab, &key, jobs) {
                Ok(true) => {}
                Ok(false) => break,
                Err(trouble) => {
                    self.differences_troubled(&key, trouble);
                    changed = true;
                }
            }
        }
        changed
    }

    /// The pair of `key` is not compared as begun: it begins again at a lower resolution, or it has
    /// failed.
    fn differences_troubled(&mut self, key: &Key, trouble: Trouble) {
        self.stop_differences();
        let Some(couple) = self.differing.couple_mut(key) else {
            return;
        };
        let (done, said) = match trouble {
            Trouble::Large | Trouble::Marks if key.ppi(couple.at + 1).is_some() => {
                let old = couple.anew(couple.at + 1);
                self.drop_couples(vec![old]);
                return;
            }
            Trouble::Large => (Done::Large, Fault::TooLarge.to_string()),
            Trouble::Marks => (Done::Failed, Fault::TooLarge.to_string()),
            Trouble::Fault(said) => (Done::Failed, said),
        };
        tracing::warn!(
            error = said,
            page = of(&key.of, Side::Second).page,
            "the comparison of two pages failed"
        );
        let held = couple.end(done);
        self.drop_and_reclaim(held, true);
    }

    /// Auto's bound of the plates of a page: those of a pair take an eighth of the machine's memory at
    /// most.
    fn differences_plates(&self) -> u64 {
        bound_in(2 * self.differing.limits.plates, self.machine_memory) / 2
    }

    /// The bounds on this machine. A chosen resolution has more: a quarter of the memory for the
    /// plates of a pair, and one page may take all of it; 1/64 of it for the marks of one.
    fn differences_most(&self) -> Most {
        let limits = self.differing.limits;
        let plates = self.differences_plates();
        let auto = Most {
            plates,
            pair: 2 * plates,
            held_to: false,
            marks: limits.marks,
            all: limits.unseen,
        };
        let Some(memory) = self.machine_memory else {
            return auto;
        };
        if self.comparison_ppi() == ComparisonPpi::Auto {
            return auto;
        }
        let pair = auto.pair.max(memory / 4);
        let marks = auto.marks.max(memory / 64);
        Most {
            plates: pair,
            pair,
            held_to: true,
            marks,
            all: auto.all.max(2 * marks),
        }
    }

    /// The sheets of the pair of `key`, each at its `ppi`: pages of `tab` and of the first file.
    fn sheets(&self, tab: WindowId, key: &Key, ppi: [u32; 2]) -> Result<Sheets, Trouble> {
        let first = self.tabs.compared(tab).map(|of| of.first);
        let sheet = |of: &Of, window: Option<WindowId>, ppi: u32| {
            let open = self.documents.get(&of.document);
            let (view, open) = (window.and_then(|window| self.views.get(&window)))
                .zip(open)
                .ok_or(Fault::Stale)?;
            let trouble = |error: DrawError| Trouble::Fault(error.to_string());
            let (tilt, document) = (of.how.tilt, open.document.tilted(of.how.tilt));
            let raster = guarded(|| self.render.raster(&document, of.page, ppi));
            let raster = raster.map_err(trouble)?;
            if raster.0.max(raster.1) > MAX_SIDE {
                return Err(Trouble::Large);
            }
            let boxes = guarded(|| self.render.boxes(&open.document, of.page)).map_err(trouble)?;
            let upright = view.upright.ok_or(Fault::Stale)?;
            let trim = boxes.trim.rect;
            let ink = |ink: &ListedInk| Ink {
                name: ink.name.clone(),
                kind: match view.inks.kind(&ink.name) {
                    _ if PROCESS.contains(&ink.name.as_str()) => InkKind::Process,
                    ifpdf_view_drawing::InkKind::Technical => InkKind::Technical,
                    ifpdf_view_drawing::InkKind::Varnish => InkKind::Varnish,
                    _ => InkKind::Spot,
                },
                lab: None,
            };
            Ok(Sheet {
                raster,
                ppi,
                to_page: undone(tilt.after(boxes.device, upright)).ok_or(Fault::Value)?,
                // A slanted box is no rectangle: the picture finds the place.
                trim: Some([trim.left, trim.top, trim.right, trim.bottom])
                    .filter(|[left, top, right, bottom]| left < right && top < bottom)
                    .filter(|_| tilt == Tilt::NONE),
                inks: view.inks.every().iter().map(ink).collect(),
            })
        };
        let [one, other] = &key.of;
        let (first, second) = (sheet(one, first, ppi[0])?, sheet(other, Some(tab), ppi[1])?);
        if !key.mirrored {
            return Ok(([first, second], None));
        }
        let own = second.raster.0;
        Ok(([first, flipped(second)], Some(own)))
    }

    /// Starts the next call of the pair of `key`. `false`: all that is left flies or waits for one
    /// that does.
    fn compare_on(&mut self, tab: WindowId, key: &Key, jobs: &Jobs) -> Result<bool, Trouble> {
        let (side, most) = (self.differing.side, self.differences_most());
        if self.differing.couple(key).is_none() {
            self.differing.couples.push(Couple::new(key.clone()));
        }
        if let Some(couple) = self.differing.couple(key)
            && couple.plates.is_none()
        {
            let sheets = self.sheets(tab, key, couple.ppi())?;
            // An empty list tells of an empty page only where the file's inks are known.
            let known = |of: &Of| {
                let info = self.info.get(&of.document);
                matches!(info, Some(InfoState::Ready(info)) if info.inks().is_ok())
            };
            let none = key.of.iter().all(known) && sheets.0.iter().all(|of| of.inks.is_empty());
            if let Some(couple) = self.differing.couple_mut(key) {
                if none {
                    let _nothing = couple.end(Done::Whole(None));
                    return Ok(true);
                }
                couple.begin(sheets, side, most)?;
            }
        }
        let flies = |part: Part| {
            let same = |flight: &Flight| flight.part == part;
            self.differing.flights.iter().any(same)
        };
        let Some(couple) = self.differing.couple(key) else {
            return Ok(false);
        };
        let Some([filled, empty]) = &couple.plates else {
            return Ok(false);
        };
        let [one, other] = filled;
        // The middle of what the window shows, as a part of the page.
        let seat = (self.marked_panes(tab).max_by_key(|pane| *pane == tab)).unwrap_or(tab);
        let middle = match self.move_key(seat) {
            Some((_, shown, _, _, visible, _)) if shown > 0 => {
                let size = self.views.get(&seat).and_then(|view| view.size);
                let points = 72.0 / f64::from(shown);
                let part = |from: i64, long: u32, of: f64| {
                    ((from as f64 + f64::from(long) / 2.0) * points / of).clamp(0.0, 1.0)
                };
                size.map(|[width, height]| {
                    [
                        part(i64::from(visible.x), visible.width, width),
                        part(i64::from(visible.y), visible.height, height),
                    ]
                })
            }
            _ => None,
        }
        .unwrap_or([0.5, 0.5]);
        let (at, ppi) = (couple.at, couple.ppi()[0]);
        let [plates_bytes, marks_bytes] = couple.bytes();
        let (part, zones, run): (Part, Vec<usize>, Work) = if let Some(page) = couple.page() {
            let sheet = of(&couple.sheets, page).clone();
            let across = sheet.raster.0.div_ceil(side) as usize;
            let index = |(column, row): (u32, u32)| row as usize * across + column as usize;
            let order = crate::prepare::plan(
                sheet.raster,
                side / TILE_SIDE,
                couple.on_sheet(page, middle),
                &HashSet::new(),
                0,
                u64::MAX,
            );
            let left = |at: &(u32, u32)| {
                of(&couple.blocks, page).get(index(*at)) == Some(&false)
                    && !flies(Part::Block(page, index(*at)))
            };
            let Some(block) = order.blocks.iter().map(|block| block.at).find(left) else {
                return Ok(false);
            };
            let plates = Arc::clone(of(empty, page));
            let run = self.block_work(
                of(&key.of, page),
                (sheet, couple.mirror(page)),
                plates,
                block,
            )?;
            (Part::Block(page, index(block)), Vec::new(), run)
        } else if let Some(plan) = &couple.plan {
            let to = couple.on_sheet(Side::Second, middle);
            let far = |zone: usize| {
                let [first, second] = plan.needs(zone);
                let Some([left, top, right, bottom]) = second.or(first) else {
                    return 0;
                };
                let x = f64::midpoint(f64::from(left), f64::from(right)) - to.0;
                let y = f64::midpoint(f64::from(top), f64::from(bottom)) - to.1;
                x.hypot(y) as u64
            };
            let flown = self
                .differing
                .flights
                .iter()
                .flat_map(|flight| &flight.zones);
            let left = nearest(&couple.zones, flown, far);
            let Some(first) = left.first() else {
                return Ok(false);
            };
            let mut zones = Vec::with_capacity(left.len());
            for zone in &left {
                let job = plan.job(*zone, &one.kept, &other.kept)?;
                zones.push(job.ok_or(Fault::Tile)?);
            }
            let run: Work = Box::new(move |stop| {
                let mut found = Vec::with_capacity(zones.len());
                for zone in zones {
                    if stop.is_stopped() {
                        return Err(JobError::Stopped);
                    }
                    let (told, unlike) = zone.run_unlike();
                    if let Some(fault) = told.failed() {
                        return Ok((Given::Fault(fault), CallLog::default()));
                    }
                    found.push(unlike);
                }
                Ok((Given::Zones(found), CallLog::default()))
            });
            (Part::Zones(*first), left, run)
        } else {
            if flies(Part::Place) {
                return Ok(false);
            }
            let (sheets, plates) = (couple.sheets.clone(), filled.clone());
            let hand = key.hand.clone();
            let run: Work = Box::new(move |stop| {
                let pages = SIDES.map(|side| Page {
                    overview: &of(&plates, side).overview,
                    kept: &of(&plates, side).kept,
                });
                let find =
                    |want: &Want| find_place(want, &sheets, pages, None, &|| stop.is_stopped());
                let set = hand.map(|hand| (placed(&hand, &sheets), hand));
                let place = match set {
                    Some((placement, hand)) => place_by_hand(placement, &hand, &find),
                    None => find(&Want::Picture),
                };
                let given = match place {
                    Ok(place) => Given::Place(Box::new(place.ok_or(JobError::Stopped)?)),
                    Err(fault) => Given::Fault(fault),
                };
                Ok((given, CallLog::default()))
            });
            (Part::Place, Vec::new(), run)
        };
        self.differing.number += 1;
        let number = self.differing.number;
        self.differing.flights.push(Flight {
            number,
            window: tab,
            key: key.clone(),
            at,
            part,
            zones,
        });
        let stage = match part {
            Part::Block(Side::First, _) => "first",
            Part::Block(..) => "second",
            Part::Place => "place",
            Part::Zones(_) => "zones",
        };
        let detail = vec![
            ("page", of(&key.of, Side::Second).page.into()),
            ("ppi", ppi.into()),
            ("stage", stage.into()),
            ("plates_bytes", plates_bytes.into()),
            ("marks_bytes", marks_bytes.into()),
        ];
        let handle = jobs.spawn(Job::new(move |stop| {
            let start = Instant::now();
            let (given, log) = run(stop)?;
            let log = CallLog {
                start: Some(start),
                end: Some(Instant::now()),
                ..log
            };
            Ok(Box::new(Landed { given, log }))
        }));
        let log = self.job_spawned(Some(tab), "differences", detail);
        self.running.push(Running {
            window: tab,
            kind: Kind::Differences,
            generation: number,
            trial: 0,
            handle,
            log,
        });
        Ok(true)
    }

    /// The drawing of one block's plates, one engine call of the page as `of` has it; `mirror` is the
    /// width of the page's own raster where `sheet` is the mirror image of it.
    fn block_work(
        &mut self,
        of: &Of,
        (sheet, mirror): (Sheet, Option<u32>),
        plates: Arc<Plates>,
        (column, row): (u32, u32),
    ) -> Result<Work, Trouble> {
        let (side, n) = (self.differing.side, self.prepare_n());
        let most = bound(self.search_store);
        self.differences_leave_stores(Some(of.document));
        let open = (self.documents.get_mut(&of.document)).ok_or(Fault::Stale)?;
        let document = open.document.clone();
        let kept = (open.codes).own_store(User::Compare, &document, most);
        let document = document.tilted(of.how.tilt);
        if !self.differing.stores.contains(&of.document) {
            self.differing.stores.push(of.document);
        }
        let (x, y) = (column * side, row * side);
        let width = side.min(sheet.raster.0 - x);
        let (x, width) = match mirror {
            Some(own) => {
                let left = sheet.raster.0 - x - width;
                (left, width.min(own - left))
            }
            None => (x, width),
        };
        let region = Region {
            x,
            y,
            width,
            height: side.min(sheet.raster.1 - y),
        };
        let mut request = plates_request(
            of.page,
            sheet.ppi,
            region,
            (1, 4),
            &kept,
            of.how.clone(),
            Cancel::new(),
        );
        request.spots = census_spots(self.info.get(&of.document), of.page);
        let render = Arc::clone(&self.render);
        let want = Budget::process().threads().div_ceil(n);
        Ok(Box::new(move |stop| {
            // Held while the call runs: the store is not let go under it.
            let _kept = kept;
            let cancel = request.cancel.clone();
            stop.on_stop(move || cancel.cancel());
            let start = Instant::now();
            let tiles = with_call_want(want, || guarded(|| render.plates(&document, &request)));
            let engine = start.elapsed();
            let tiles = tiles.map_err(|error| match error {
                DrawError::Canceled => JobError::Stopped,
                error => JobError::Failed(draw_error(&error)),
            })?;
            let log = CallLog {
                engine: Some(engine),
                megapixels: f64::from(region.width) * f64::from(region.height) / 1e6,
                grant: last_grant(),
                ..CallLog::default()
            };
            let given = packed(&tiles, &sheet, mirror, &plates).unwrap_or_else(Given::Fault);
            Ok((given, log))
        }))
    }

    /// Takes a call's result, unless it was let go. Whether the pair is done.
    pub(super) fn apply_differences(&mut self, number: u64, result: JobResult) -> bool {
        let flights = &mut self.differing.flights;
        let at = flights.iter().position(|flight| flight.number == number);
        let Some(flight) = at.map(|at| flights.remove(at)) else {
            return false;
        };
        let (side, most) = (self.differing.side, self.differences_most());
        let given = match result.map(|value| value.downcast::<Landed>()) {
            Ok(Ok(landed)) => landed.given,
            Err(JobError::Stopped) | Ok(Err(_)) => return false,
            Err(error) => {
                let said = format!("{:?}", error.to_error());
                self.differences_troubled(&flight.key, Trouble::Fault(said));
                return true;
            }
        };
        let couple = self.differing.couple_mut(&flight.key);
        let Some(couple) = couple.filter(|couple| couple.at == flight.at && couple.done.is_none())
        else {
            return false;
        };
        if let (Part::Block(page, _), Given::Unknown(names)) = (flight.part, &given) {
            let mut sheets = couple.sheets.clone();
            let more = names.iter().map(|name| Ink {
                name: name.clone(),
                kind: InkKind::Spot,
                lab: None,
            });
            of_mut(&mut sheets, page).inks.extend(more);
            let begun = couple.begin((sheets, couple.mirror), side, most);
            self.stop_differences();
            if let Err(trouble) = begun {
                self.differences_troubled(&flight.key, trouble);
            }
            return false;
        }
        match couple.land(flight.part, &flight.zones, given, most) {
            Ok(false) => false,
            Ok(true) => {
                let marks = couple.unlike.take().map(Arc::new);
                let held = couple.end(Done::Whole(marks));
                self.drop_and_reclaim(held, true);
                true
            }
            Err(trouble) => {
                self.differences_troubled(&flight.key, trouble);
                true
            }
        }
    }

    /// Small blocks and small bounds: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn set_differences_blocks(&mut self, side: u32, [plates, marks, unseen]: [u64; 3]) {
        self.differing.side = side;
        self.differing.limits = Limits {
            plates,
            marks,
            unseen,
        };
    }

    /// The bound of the plates of a page on this machine: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn differences_plates_most(&self) -> u64 {
        self.differences_most().plates
    }

    /// The pairs held, the longest unseen first: the second's page, the resolution, how far it is in
    /// percent, `None` of one failed, 100 of a whole one: for the tests of this crate.
    #[cfg(test)]
    pub(crate) fn differences_held(&self) -> Vec<(usize, u32, Option<u32>)> {
        let held = |couple: &Couple| {
            let far = match couple.done {
                Some(Done::Large | Done::Failed) => None,
                Some(Done::Whole(_)) => Some(100),
                None => Some(couple.percent()),
            };
            (of(&couple.key.of, Side::Second).page, couple.ppi()[0], far)
        };
        self.differing.couples.iter().map(held).collect()
    }

    /// Where a place of each page shown in points, of the pair compared last, lies in its user space: for
    /// the tests of this crate.
    #[cfg(test)]
    pub(crate) fn differences_maps(&self) -> [[f64; 6]; 2] {
        let couple = self.differing.couples.last().expect("a pair");
        couple.sheets.each_ref().map(|sheet| sheet.to_page)
    }
}

/// What a call does off the window's thread.
type Work = Box<dyn FnOnce(&JobStop) -> Result<(Given, CallLog), JobError> + Send>;
