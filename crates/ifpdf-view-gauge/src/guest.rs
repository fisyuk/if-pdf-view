//! The Size Gauge as a guest of View's interface: its
//! twelve commands, its tool, its state by window number and its settings, one for the
//! application, read by `Query::Settings` and kept by `Query::Save`. View tells it
//! of a window's new document, page, frame and closing.

use std::collections::BTreeMap;
use std::sync::Arc;

use ifpdf_view_extension::{
    About, Answer, CommandDecl, Declaration, Effect, Failure, GivenSize, Guest, Icon, Invocation,
    PagePoint, PointerShape, Query, Reach, Read, Reply, Request, Response, Shows, SizeTable, Text,
    ToolDecl, ToolbarPlace, Unit,
};
use ifpdf_view_guests::look::{self, ColorSettings, FadingSettings, Look};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::given::{given, mm};
use crate::tool::{Edge, GAUGE_ICON, Sight, SizeGauge, band_menu, size_held};
use crate::*;

/// The settings of a command that takes none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoSettings {}

/// The output of a command that gives none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoOutput {}

/// The settings of `gauge.set`: a page, a point of each line in its default user space, whether the
/// lines are upright on the shown page (level when left out), and how near each place is known, in
/// shown points.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSettings {
    /// The page, from 1.
    pub page: usize,
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
    #[serde(default)]
    pub upright: Option<bool>,
    /// The lines' angle on the shown page, degrees counterclockwise from the level, −180 to 180;
    /// not with `upright`. Both left out: level.
    #[serde(default)]
    pub angle: Option<f64>,
    /// The band's angle as seen becomes the one in effect.
    #[serde(default)]
    pub next: Option<bool>,
    #[serde(default)]
    pub from_near: Option<f64>,
    #[serde(default)]
    pub to_near: Option<f64>,
}

/// The output of `gauge.set`: the band's [`Gauged`]; an empty object where it changed nothing (no
/// window or no document).
#[derive(Serialize, JsonSchema)]
pub struct SetOutput {
    #[serde(flatten)]
    pub gauged: Option<Gauged>,
}

/// The settings of `gauge.show`: what is given is set, the rest kept. `size` 0 is free, else 0.01 to
/// 10 000 mm, in `unit`, millimeters when left out; `upright` as seen. `rule`, in place of `size`,
/// a given size by its id.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowSettings {
    /// True is `angle` 90, false 0.
    #[serde(default)]
    pub upright: Option<bool>,
    /// The next band's angle as seen, degrees counterclockwise from the level, −180 to 180: the
    /// held band turns about its middle; where it is larger than the stage at that angle, it goes.
    #[serde(default)]
    pub angle: Option<f64>,
    /// True: no angle, the next clicks take it from the artwork; the held band goes. Not with
    /// `upright` or `angle`.
    #[serde(default)]
    pub take: Option<bool>,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub unit: Units,
    /// The id of a size of the list's tabs.
    #[serde(default)]
    pub rule: Option<String>,
}

/// The settings of `gauge.snap`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapSettings {
    /// Whether a line under the pointer stops on the artwork's edge.
    pub on: bool,
}

/// The settings of `gauge.estimate`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EstimateSettings {
    /// Whether the label of a band under an inch ends with the type size it stands for.
    pub on: bool,
}

/// The settings of `gauge.note`: the size's place in the user's list, and where it is from, empty
/// for nothing.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteSettings {
    /// From 1.
    pub place: usize,
    /// At most 120 characters; a longer note is cut.
    pub note: String,
}

/// The settings of `gauge.keep`: the size as in `gauge.show`; left out, the held band's as shown,
/// else the size in effect.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepSettings {
    /// Left out: the size in effect, exactly, where no band is held or the held one is of it; else
    /// the held band's, as shown.
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub unit: Units,
    #[serde(default)]
    pub upright: Option<bool>,
    /// The size's angle as seen, −180 to 180; not with `upright`. Both left out: the held band's,
    /// else the one in effect, else level.
    #[serde(default)]
    pub angle: Option<f64>,
    /// At most 40 characters; a longer name is cut.
    #[serde(default)]
    pub name: Option<String>,
}

/// The settings of `gauge.name`: the size's place in the user's list, and its name, empty for none.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NameSettings {
    /// From 1.
    pub place: usize,
    /// At most 40 characters; a longer name is cut.
    pub name: String,
}

/// The settings of `gauge.drop`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DropSettings {
    /// The size's place in the user's list, from 1.
    pub place: usize,
}

/// The output of `gauge.state` (the feature `testing`): the window's gauge as the guest holds it,
/// for the tests of View's side; `None` for a window it holds nothing of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateOutput {
    /// The held band: page, a point of each line, the ± of each, the angle on the page.
    pub held: Option<[f64; 8]>,
    pub angle: Option<f64>,
    pub size: Option<f64>,
    /// The given size in effect.
    pub rule: Option<GivenSize>,
    pub epoch: u64,
}

impl StateOutput {
    #[cfg(feature = "testing")]
    fn of(state: &GaugeState) -> StateOutput {
        StateOutput {
            held: state.held.map(|band| {
                let (from, to) = (band.from, band.to);
                [
                    from.at.page as f64,
                    from.at.x,
                    from.at.y,
                    from.near,
                    to.at.x,
                    to.at.y,
                    to.near,
                    band.angle,
                ]
            }),
            angle: state.angle,
            size: state.size,
            rule: state.rule.as_deref().cloned(),
            epoch: state.epoch,
        }
    }

    /// The window's gauge again.
    pub fn state(&self) -> GaugeState {
        let held = self
            .held
            .map(|[page, fx, fy, fnear, tx, ty, tnear, angle]| {
                let line = |x, y, near| GaugeLine {
                    at: PagePoint {
                        page: page as usize,
                        x,
                        y,
                    },
                    near,
                };
                Band {
                    from: line(fx, fy, fnear),
                    to: line(tx, ty, tnear),
                    angle,
                }
            });
        GaugeState {
            held,
            angle: self.angle,
            size: self.size,
            rule: self.rule.clone().map(Arc::new),
            epoch: self.epoch,
        }
    }
}

/// The gauge's settings, one for the application: the sizes the user kept, the lines' color and
/// Fading, the catch's and the estimate's switches.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    pub sizes: Vec<KeptSize>,
    pub look: Look,
    pub snap: bool,
    pub estimate: bool,
}

/// The look of the lines at first.
const LOOK_DEFAULT: Look = Look {
    color: COLOR_DEFAULT,
    fading: FADING_DEFAULT,
};

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            sizes: Vec::new(),
            look: LOOK_DEFAULT,
            snap: true,
            estimate: false,
        }
    }
}

impl Kept {
    /// The settings as stored, each value read alone: one missing or not of its form is its
    /// default, and the rest stay (as the arrangement read the old keys).
    fn read(value: &Value) -> Kept {
        let d = Kept::default();
        let get = |key: &str| value.get(key);
        Kept {
            sizes: get("sizes").map_or_else(Vec::new, |sizes| {
                read_kept(sizes.clone()).unwrap_or_default()
            }),
            look: Look::read(value, d.look),
            snap: get("snap").and_then(Value::as_bool).unwrap_or(d.snap),
            estimate: (get("estimate").and_then(Value::as_bool)).unwrap_or(d.estimate),
        }
    }

    fn value(&self) -> Value {
        stored(
            &self.sizes,
            &look::name(self.look.color),
            self.look.fading,
            self.snap,
            self.estimate,
        )
    }
}

/// The stored form of the gauge's settings, the one [`Kept`] reads: only the values off their
/// defaults, as the arrangement stored the old keys ("stored only while not the default"); View
/// writes the old keys' values in it once.
pub fn stored(sizes: &[KeptSize], color: &str, fading: u32, snap: bool, estimate: bool) -> Value {
    let d = Kept::default();
    let mut form = serde_json::Map::new();
    let mut put = |key: &str, off: bool, value: Value| {
        if off {
            form.insert(key.to_string(), value);
        }
    };
    put("sizes", !sizes.is_empty(), json!(sizes));
    put("snap", snap != d.snap, json!(snap));
    put("estimate", estimate != d.estimate, json!(estimate));
    let color = look::read(color).unwrap_or(d.look.color);
    Look { color, fading }.write(d.look, &mut form);
    Value::Object(form)
}

/// A window's state: the gauge's and its tool's.
#[derive(Default)]
struct Window {
    gauge: GaugeState,
    tool: SizeGauge,
}

/// The Size Gauge, View's built-in extension `view.gauge`.
#[derive(Default)]
pub struct Gauge {
    windows: BTreeMap<u64, Window>,
    /// The settings as last read, with the stored value they were read from: read again only
    /// when that value changes.
    kept: Option<(Value, Kept)>,
}

fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

fn command<S: JsonSchema, O: JsonSchema>(id: &str) -> CommandDecl {
    CommandDecl {
        id: id.to_string(),
        settings: schema::<S>(),
        output: schema::<O>(),
        menu: None,
        chord: None,
        toolbar: None,
        mcp: false,
        ..Default::default()
    }
}

/// The settings of `id`, refused as View refuses a command's settings.
fn settings<S: DeserializeOwned>(id: &str, value: Value) -> Result<S, Failure> {
    serde_json::from_value(value).map_err(|error| settings_error(id, error))
}

/// View's answer was not the one its query takes.
pub(crate) fn out_of_place(query: &str) -> Failure {
    Failure::new("extension.failed")
        .arg("id", GAUGE)
        .arg("reason", format!("an answer out of place to `{query}`"))
}

/// What the window shows, `None` with no document.
fn shows(reach: &mut dyn Reach, window: u64) -> Result<Option<Shows>, Failure> {
    match reach.ask(Query::Shows { window })? {
        Answer::Shows(shows) => Ok(shows),
        _ => Err(out_of_place("shows")),
    }
}

fn unit(reach: &mut dyn Reach) -> Result<Unit, Failure> {
    match reach.ask(Query::Unit)? {
        Answer::Unit(unit) => Ok(unit),
        _ => Err(out_of_place("unit")),
    }
}

/// The tool in hand in the window.
fn in_hand(reach: &mut dyn Reach, window: u64) -> Result<Option<String>, Failure> {
    match reach.ask(Query::Tool { window })? {
        Answer::Tool(tool) => Ok(tool),
        _ => Err(out_of_place("tool")),
    }
}

/// The settings, read again where their stored value changed since.
fn refresh<'k>(
    kept: &'k mut Option<(Value, Kept)>,
    reach: &mut dyn Reach,
) -> Result<&'k Kept, Failure> {
    let value = match reach.ask(Query::Settings)? {
        Answer::Settings(value) => value,
        _ => return Err(out_of_place("settings")),
    };
    if kept.as_ref().is_none_or(|(read, _)| *read != value) {
        let read = Kept::read(&value);
        *kept = Some((value, read));
    }
    Ok(kept.as_ref().map(|(_, kept)| kept).expect("read above"))
}

fn output(value: impl Serialize) -> Result<Response, Failure> {
    let value = serde_json::to_value(value).map_err(|error| {
        Failure::new("command.output")
            .arg("id", GAUGE)
            .arg("reason", error)
    })?;
    Ok(Response::Output(value))
}

/// The sizes the other extensions give now.
fn sizes(reach: &mut dyn Reach) -> Result<Vec<SizeTable>, Failure> {
    match reach.ask(Query::Sizes)? {
        Answer::Sizes(tables) => Ok(tables),
        _ => Err(out_of_place("sizes")),
    }
}

/// What tells the givers the given size in effect, `None` where it is none any more.
fn taken(rule: Option<&GivenSize>) -> Effect {
    Effect::SizeTaken {
        id: rule.map(|rule| rule.id.clone()),
    }
}

/// A command that gives nothing but `effects`.
fn ran(effects: Vec<Effect>) -> Response {
    Response::Ran {
        output: json!({}),
        effects,
    }
}

impl Gauge {
    pub fn new() -> Gauge {
        Gauge::default()
    }

    /// The settings now.
    fn kept(&mut self, reach: &mut dyn Reach) -> Result<Kept, Failure> {
        refresh(&mut self.kept, reach).cloned()
    }

    /// Keeps `kept` as the application's settings: only during a command's run.
    fn save(&mut self, reach: &mut dyn Reach, kept: Kept) -> Result<(), Failure> {
        let value = kept.value();
        match reach.ask(Query::Save {
            settings: value.clone(),
        })? {
            Answer::Done => {}
            _ => return Err(out_of_place("save")),
        }
        self.kept = Some((value, kept));
        Ok(())
    }

    /// Changes the settings by `change` and keeps them.
    fn change(
        &mut self,
        reach: &mut dyn Reach,
        change: impl FnOnce(&mut Kept),
    ) -> Result<(), Failure> {
        let mut kept = self.kept(reach)?;
        change(&mut kept);
        self.save(reach, kept)
    }

    fn gauge(&mut self, window: u64) -> &mut GaugeState {
        &mut self.windows.entry(window).or_default().gauge
    }

    /// `gauge.set`: holds the band and gives its readings. The page check is the Ink Meter's
    /// (`command.settings`); a line the stage does not hold is `gauge.outside`, every line
    /// until the page's boxes are read; a window with no document changes nothing.
    fn set(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        s: SetSettings,
    ) -> Result<Option<Gauged>, Failure> {
        let angle = given_angle(GAUGE_SET, s.upright, s.angle)?;
        let Some(shows) = shows(reach, window)? else {
            return Ok(None);
        };
        let angle = match s.angle {
            Some(given) if shows.tilt.is_some() => Some(finer(given)),
            _ => angle,
        };
        if s.page == 0 || s.page > shows.pages {
            return Err(settings_error(
                GAUGE_SET,
                format!("page is 1–{}", shows.pages),
            ));
        }
        if s.page != shows.page {
            return Err(settings_error(
                GAUGE_SET,
                format!("page is the page shown, {}", shows.page),
            ));
        }
        let Some(device) = shows.page_device() else {
            return Err(Failure::new("gauge.outside"));
        };
        let stage = shows.sheet();
        let (from, to) = ([s.from_x, s.from_y], [s.to_x, s.to_y]);
        let inside = ifpdf_view_tape::inside;
        if !inside(device, stage, from) || !inside(device, stage, to) {
            return Err(Failure::new("gauge.outside"));
        }
        let line = |[x, y]: [f64; 2], near: Option<f64>| GaugeLine {
            at: PagePoint { page: s.page, x, y },
            near: near.unwrap_or_default().max(0.0),
        };
        let band = Band {
            from: line(from, s.from_near),
            to: line(to, s.to_near),
            angle: angle.unwrap_or_default(),
        };
        let gauge = self.gauge(window);
        gauge.held = Some(band);
        let seen = Some(crate::tool::angle_seen(&shows, band.angle));
        if s.next == Some(true) && gauge.angle != seen {
            gauge.angle = seen;
            gauge.epoch += 1;
        }
        Ok(Some(gauged(device, &band)))
    }

    /// `gauge.show`: the direction and the size of the next band, a number or a given size;
    /// another one clears the held band and ends one in progress. A given size leaves the
    /// direction. What it tells the givers is the answer ([`taken`]): the same one taken again too,
    /// since its giver may have shown another tab meanwhile.
    fn show(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        s: ShowSettings,
    ) -> Result<Vec<Effect>, Failure> {
        if s.take.is_some() && (s.upright.is_some() || s.angle.is_some()) {
            return Err(settings_error(GAUGE_SHOW, "one of upright, angle and take"));
        }
        let angle = match (given_angle(GAUGE_SHOW, s.upright, s.angle)?, s.take) {
            (Some(angle), _) => Some(Some(angle)),
            (None, Some(true)) => Some(None),
            (None, _) => None,
        };
        let rule = match (s.rule.as_deref(), s.size) {
            (None, _) => None,
            (Some(_), Some(_)) => return Err(settings_error(GAUGE_SHOW, "a rule or a size")),
            (Some(id), None) => {
                let found = given(&sizes(reach)?, id).cloned().map(Arc::new);
                let unknown = || settings_error(GAUGE_SHOW, format!("no size {id}"));
                Some(found.ok_or_else(unknown)?)
            }
        };
        let size = s.size.map(|size| asked(GAUGE_SHOW, size, s.unit.into()));
        let size = size.transpose()?;
        let named = rule.is_some();
        let shows = shows(reach, window)?;
        let unit = unit(reach)?;
        let gauge = self.gauge(window).clone();
        let angle = angle.unwrap_or(gauge.angle);
        let (size, rule) = match (rule, size) {
            (Some(rule), _) => (Some(mm(rule.size)), Some(rule)),
            (None, Some(size)) => (size, None),
            (None, None) => (gauge.size, gauge.rule.clone()),
        };
        let changed = !same_rule(rule.as_deref(), gauge.rule.as_deref());
        let told = (named || changed).then(|| taken(rule.as_deref()));
        let other = !same(size, gauge.size) || changed;
        if other {
            *self.gauge(window) = GaugeState {
                angle,
                size,
                rule,
                ..gauge.cleared()
            };
        } else if angle != gauge.angle {
            // A change of the angle turns the held band; only the empty field drops it.
            let view = shows.map(|shows| Sight {
                shows,
                gauge: gauge.clone(),
                unit,
            });
            let held = view.as_ref().and_then(|view| {
                let seen = angle?;
                let band = gauge.held?;
                turned(view, &band, view.angle_on_page(seen))
            });
            *self.gauge(window) = GaugeState {
                held,
                angle,
                epoch: gauge.epoch + 1,
                ..gauge
            };
        }
        Ok(told.into_iter().collect())
    }

    /// `gauge.keep`: the size into the list, if it is not there, and into effect; a held band is made
    /// of it about its middle, in its own direction whichever the size is kept for.
    fn keep(
        &mut self,
        reach: &mut dyn Reach,
        window: u64,
        s: &KeepSettings,
    ) -> Result<Vec<Effect>, Failure> {
        let given = given_angle(GAUGE_KEEP, s.upright, s.angle)?;
        let shows = shows(reach, window)?;
        let unit = unit(reach)?;
        let gauge = self.gauge(window).clone();
        let view = shows.map(|shows| Sight {
            shows,
            gauge: gauge.clone(),
            unit,
        });
        let held = gauge.held.zip(view.as_ref()).and_then(|(band, view)| {
            let seen = view.angle_seen(band.angle);
            Some((gauged(view.device()?, &band).size, seen))
        });
        let mm = match s.size {
            Some(size) => asked(GAUGE_KEEP, size, s.unit.into())?,
            None => {
                let mm = match held {
                    Some((points, _)) => {
                        size_held(gauge.size, points).or_else(|| as_shown(points, unit))
                    }
                    None => gauge.size,
                };
                mm.filter(|mm| in_range(*mm))
            }
        };
        let mm = mm.ok_or_else(|| settings_error(GAUGE_KEEP, "no size to keep"))?;
        // the held band's as seen, else the one in effect, else level.
        let angle = (given.or(held.map(|(_, seen)| seen)).or(gauge.angle)).unwrap_or_default();
        let mut kept = self.kept(reach)?;
        if !kept_at(&kept.sizes, angle, mm) {
            if kept.sizes.len() >= KEPT {
                let full = format!("the list holds {KEPT} sizes");
                return Err(settings_error(GAUGE_KEEP, full));
            }
            let (upright, angle) = stored_angle(angle);
            kept.sizes.push(KeptSize {
                name: clean(s.name.as_deref().unwrap_or_default(), NAME),
                mm,
                upright,
                angle,
                note: String::new(),
            });
            self.save(reach, kept)?;
        }
        let held = gauge
            .held
            .zip(view.as_ref())
            .and_then(|(band, view)| remade(view, &band, mm / MM_PER_POINT, [0.0; 2]))
            .map(|band| Band {
                from: GaugeLine {
                    near: 0.0,
                    ..band.from
                },
                to: GaugeLine {
                    near: 0.0,
                    ..band.to
                },
                ..band
            });
        *self.gauge(window) = GaugeState {
            held,
            angle: Some(angle),
            size: Some(mm),
            rule: None,
            epoch: gauge.epoch + 1,
        };
        let told = gauge.rule.is_some().then(|| taken(None));
        Ok(told.into_iter().collect())
    }

    /// Changes the size at `place`, from 1, of the list by `change`.
    fn change_kept(
        &mut self,
        reach: &mut dyn Reach,
        id: &str,
        place: usize,
        change: impl FnOnce(&mut Vec<KeptSize>, usize),
    ) -> Result<(), Failure> {
        let held = self.kept(reach)?.sizes.len();
        let index = place.checked_sub(1).filter(|index| *index < held);
        let Some(index) = index else {
            return Err(settings_error(
                id,
                format!("place is in the list, 1–{held}"),
            ));
        };
        self.change(reach, |kept| change(&mut kept.sizes, index))
    }

    fn command(
        &mut self,
        reach: &mut dyn Reach,
        window: Option<u64>,
        id: &str,
        value: Value,
    ) -> Result<Response, Failure> {
        match id {
            GAUGE_SET => {
                let s: SetSettings = settings(id, value)?;
                let gauged = match window {
                    Some(window) => self.set(reach, window, s)?,
                    None => None,
                };
                output(SetOutput { gauged })
            }
            GAUGE_CLEAR => {
                let NoSettings {} = settings(id, value)?;
                if let Some(window) = window
                    && shows(reach, window)?.is_some()
                {
                    let gauge = self.gauge(window);
                    *gauge = gauge.cleared();
                }
                output(NoOutput {})
            }
            GAUGE_SHOW => {
                let s: ShowSettings = settings(id, value)?;
                let effects = match window {
                    Some(window) => self.show(reach, window, s)?,
                    None => Vec::new(),
                };
                Ok(ran(effects))
            }
            GAUGE_KEEP => {
                let s: KeepSettings = settings(id, value)?;
                let effects = match window {
                    Some(window) => self.keep(reach, window, &s)?,
                    None => Vec::new(),
                };
                Ok(ran(effects))
            }
            GAUGE_NAME => {
                let s: NameSettings = settings(id, value)?;
                self.change_kept(reach, id, s.place, |sizes, index| {
                    if let Some(size) = sizes.get_mut(index) {
                        size.name = clean(&s.name, NAME);
                    }
                })?;
                output(NoOutput {})
            }
            GAUGE_DROP => {
                let s: DropSettings = settings(id, value)?;
                self.change_kept(reach, id, s.place, |sizes, index| {
                    if index < sizes.len() {
                        sizes.remove(index);
                    }
                })?;
                output(NoOutput {})
            }
            GAUGE_NOTE => {
                let s: NoteSettings = settings(id, value)?;
                self.change_kept(reach, id, s.place, |sizes, index| {
                    if let Some(size) = sizes.get_mut(index) {
                        size.note = clean(&s.note, NOTE);
                    }
                })?;
                output(NoOutput {})
            }
            GAUGE_COLOR => {
                let s: ColorSettings = settings(id, value)?;
                let color = s.rgb().map_err(|reason| settings_error(id, reason))?;
                self.change(reach, |kept| kept.look.color = color)?;
                output(NoOutput {})
            }
            GAUGE_FADING => {
                let s: FadingSettings = settings(id, value)?;
                self.change(reach, |kept| {
                    kept.look.fading = look::clamp_fading(s.percent)
                })?;
                output(NoOutput {})
            }
            GAUGE_SNAP => {
                let s: SnapSettings = settings(id, value)?;
                self.change(reach, |kept| kept.snap = s.on)?;
                output(NoOutput {})
            }
            GAUGE_ESTIMATE => {
                let s: EstimateSettings = settings(id, value)?;
                self.change(reach, |kept| kept.estimate = s.on)?;
                output(NoOutput {})
            }




            GAUGE_RESET => {
                let NoSettings {} = settings(id, value)?;
                self.change(reach, |kept| {
                    let d = Kept::default();
                    (kept.look, kept.snap, kept.estimate) = (d.look, d.snap, d.estimate);
                })?;
                let level = ShowSettings {
                    angle: Some(0.0),
                    size: Some(0.0),
                    ..ShowSettings::default()
                };
                let effects = match window {
                    Some(window) => self.show(reach, window, level)?,
                    None => Vec::new(),
                };
                Ok(ran(effects))
            }
            #[cfg(feature = "testing")]
            GAUGE_STATE => {
                let NoSettings {} = settings(id, value)?;
                let state = window.and_then(|window| self.windows.get(&window));
                output(state.map(|w| StateOutput::of(&w.gauge)))
            }
            _ => Err(Failure::new("extension.failed")
                .arg("id", GAUGE)
                .arg("reason", format!("no command `{id}`"))),
        }
    }

    /// A new frame of the repeat: a band with an end off what is shown now measures nothing.
    fn restaged(&mut self, reach: &mut dyn Reach, window: u64) -> Result<(), Failure> {
        if !self.windows.contains_key(&window) {
            return Ok(());
        }
        let shows = shows(reach, window)?;
        if let Some((device, stage)) = shows.and_then(|it| Some((it.page_device()?, it.sheet()))) {
            let off = |end: PagePoint| !ifpdf_view_tape::inside(device, stage, [end.x, end.y]);
            let gauge = self.gauge(window);
            if (gauge.held).is_some_and(|band| off(band.from.at) || off(band.to.at)) {
                *gauge = gauge.cleared();
            }
        }
        Ok(())
    }

    /// What a window shows with its gauge, `None` with no document.
    fn sight(&mut self, reach: &mut dyn Reach, window: u64) -> Result<Option<Sight>, Failure> {
        let Some(shows) = shows(reach, window)? else {
            return Ok(None);
        };
        let unit = unit(reach)?;
        if self.gauge(window).rule.is_some() {
            let tables = sizes(reach)?;
            self.settle(window, &tables);
        }
        let gauge = self.gauge(window).clone();
        Ok(Some(Sight { shows, gauge, unit }))
    }

    /// The given size in effect as `tables` give it now; one no extension gives any more, or gives
    /// as another size, stays as a plain size.
    fn settle(&mut self, window: u64, tables: &[SizeTable]) {
        let gauge = self.gauge(window);
        if let Some(rule) = &gauge.rule {
            let now = given(tables, &rule.id).filter(|now| now.size == rule.size);
            if now != Some(&**rule) {
                gauge.rule = now.cloned().map(Arc::new);
            }
        }
    }
}

impl Guest for Gauge {
    fn declare(&self) -> Declaration {
        let commands = vec![
            CommandDecl {
                refused_waiting: true,
                ..command::<SetSettings, SetOutput>(GAUGE_SET)
            },
            command::<NoSettings, NoOutput>(GAUGE_CLEAR),
            command::<ShowSettings, NoOutput>(GAUGE_SHOW),
            command::<KeepSettings, NoOutput>(GAUGE_KEEP),
            command::<NameSettings, NoOutput>(GAUGE_NAME),
            command::<DropSettings, NoOutput>(GAUGE_DROP),
            command::<NoteSettings, NoOutput>(GAUGE_NOTE),
            command::<ColorSettings, NoOutput>(GAUGE_COLOR),
            command::<FadingSettings, NoOutput>(GAUGE_FADING),
            command::<SnapSettings, NoOutput>(GAUGE_SNAP),
            command::<EstimateSettings, NoOutput>(GAUGE_ESTIMATE),
            command::<NoSettings, NoOutput>(GAUGE_RESET),
        ];
        Declaration {
            about: About {
                id: GAUGE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                author: "ifPDF View".to_string(),
                name: "tool-view-gauge".to_string(),
                about: "extension-view-gauge-about".to_string(),
            },
            commands,
            tools: vec![ToolDecl {
                id: GAUGE.to_string(),
                chord: None,
                icon: Icon(GAUGE_ICON.to_string()),
                toolbar: Some(ToolbarPlace::measure()),
                shape: PointerShape::Cross,
                aim: true,
                twice: None,
                // The letters for the box over live text; the painted edges for the catch.
                reads: vec![Read::Letters, Read::Geometry],
                claims: true,
                ..Default::default()
            }],
            texts: Vec::new(),
            ..Default::default()
        }
    }

    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
        match request {
            Request::Run {
                window,
                command,
                settings,
            } => self.command(reach, window, &command, settings),
            Request::Pointer { window, event, .. } => {
                let view = self.sight(reach, window)?;
                let unit = view.as_ref().map_or_else(Unit::default, |view| view.unit);
                let kept = refresh(&mut self.kept, reach)?;
                let tool = &mut self.windows.entry(window).or_default().tool;
                let mut edge = Edge {
                    reach,
                    window,
                    shows: view.as_ref().map(|view| view.shows),
                    failed: None,
                };
                let reply = tool.pointer(&mut edge, (kept, unit), view.as_ref(), &event);
                match edge.failed {
                    Some(failure) => Err(failure),
                    None => Ok(Response::Reply(reply)),
                }
            }
            Request::Key { window, event, .. } => {
                let view = self.sight(reach, window)?;
                let Window { gauge, tool } = self.windows.entry(window).or_default();
                Ok(Response::Reply(tool.key(
                    view.as_ref(),
                    gauge.held.is_some(),
                    &event,
                )))
            }
            Request::Shape { window, .. } => {
                let view = self.sight(reach, window)?;
                let tool = &self.windows.entry(window).or_default().tool;
                Ok(Response::Shape(tool.shape(view.as_ref())))
            }
            Request::Claims { window, .. } => {
                let view = self.sight(reach, window)?;
                let tool = &self.windows.entry(window).or_default().tool;
                Ok(Response::Claims(tool.claims(view.as_ref())))
            }
            Request::Aim { window, .. } => {
                let view = self.sight(reach, window)?;
                let tool = &self.windows.entry(window).or_default().tool;
                Ok(Response::Aim(tool.aim(view.as_ref())))
            }
            Request::Overlay { window, .. } => {
                let Some(view) = self.sight(reach, window)? else {
                    return Ok(Response::Marks(Vec::new()));
                };
                let aside = in_hand(reach, window)?.is_some_and(|id| id != GAUGE);
                let kept = refresh(&mut self.kept, reach)?;
                let tool = &self.windows.entry(window).or_default().tool;
                let mut marks = Vec::new();
                tool.overlay(kept, &view, aside, &mut marks);
                Ok(Response::Marks(marks))
            }
            Request::Options { window, .. } => {
                let tables = sizes(reach)?;
                self.settle(window, &tables);
                let view = self.sight(reach, window)?;
                let unit = unit(reach)?;
                let kept = refresh(&mut self.kept, reach)?.clone();
                let Window { gauge, tool } = self.windows.entry(window).or_default();
                let mut failed = None;
                let mut hint = |key: &str| {
                    let query = Query::Hint {
                        tool: GAUGE.to_string(),
                        key: key.to_string(),
                    };
                    match reach.ask(query) {
                        Ok(Answer::Text(text)) => text,
                        Ok(_) => {
                            failed = Some(out_of_place("hint"));
                            Text::Plain(String::new())
                        }
                        Err(failure) => {
                            failed = Some(failure);
                            Text::Plain(String::new())
                        }
                    }
                };
                let content = tool.options((&kept, gauge, unit), &tables, view.as_ref(), &mut hint);
                match failed {
                    Some(failure) => Err(failure),
                    None => Ok(Response::Content(content)),
                }
            }
            Request::Popup { window, .. } => {
                if in_hand(reach, window)?.as_deref() != Some(GAUGE) {
                    return Ok(Response::Popup(None));
                }
                let Some(view) = self.sight(reach, window)? else {
                    return Ok(Response::Popup(None));
                };
                let tool = &self.windows.entry(window).or_default().tool;
                let mut failed = None;
                let mut letter = |at: [f64; 2]| {
                    let at = view.shows.tilted(at);
                    match reach.ask(Query::Letter { window, at }) {
                        Ok(Answer::Letter(letter)) => letter,
                        Ok(_) => {
                            failed = Some(out_of_place("letter"));
                            None
                        }
                        Err(failure) => {
                            failed = Some(failure);
                            None
                        }
                    }
                };
                let popup = tool.popup(&view, &mut letter);
                match failed {
                    Some(failure) => Err(failure),
                    None => Ok(Response::Popup(popup)),
                }
            }
            // The held band's menu by the key: that of its right click, at the band.
            Request::Menu { window, .. } => {
                let Some(view) = self.sight(reach, window)? else {
                    return Ok(Response::Menu(None));
                };
                let kept = refresh(&mut self.kept, reach)?;
                Ok(Response::Menu(band_menu(kept, &view)))
            }
            // The picker of the lines' color, the application's: always.
            Request::Pick { command, settings } if command == GAUGE_COLOR => {
                let color = refresh(&mut self.kept, reach)?.look.color;
                Ok(Response::Reply(Reply::Pick {
                    title: key("gauge-picker"),
                    color,
                    run: Invocation {
                        id: command,
                        settings,
                    },
                }))
            }
            Request::Pick { .. } => Ok(Response::Reply(Reply::Ignored)),
            // The same page made anew: the band still measures it.
            Request::Opened { again: true, .. } => Ok(Response::Done),
            // An opening and a page change: the held band goes, one in progress ends.
            Request::Opened { window, .. } | Request::Page { window } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    w.gauge = w.gauge.cleared();
                }
                Ok(Response::Done)
            }
            Request::Frame { window } => {
                self.restaged(reach, window)?;
                Ok(Response::Done)
            }
            Request::Closed { window } => {
                self.windows.remove(&window);
                Ok(Response::Done)
            }
            // The letters always; the painted edges only while the catch is on, as the core kept
            // them.
            Request::Reads { .. } => {
                let mut reads = vec![Read::Letters];
                if refresh(&mut self.kept, reach)?.snap {
                    reads.push(Read::Geometry);
                }
                Ok(Response::Reads(reads))
            }
            // The gauge's tool puts no boxes beside what it finds.
            Request::Tags { .. } => Ok(Response::Tags(Vec::new())),
            // The requests of what the gauge does not hold: nothing to do.
            _ => Ok(Response::Done),
        }
    }
}

#[cfg(test)]
mod tests {
    use ifpdf_view_extension::{Mods, PointerButton, PointerEvent, PointerKind};

    use super::*;

    /// View asked for nothing: the news of a document needs no word of it.
    struct Unasked;

    impl Reach for Unasked {
        fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
            panic!("asked {query:?}");
        }
    }

    /// The held band stays on the same page made anew and goes with another document.
    #[test]
    fn a_page_made_anew_keeps_the_band() {
        let point = |x, y| PagePoint { page: 1, x, y };
        let line = |at| GaugeLine { at, near: 0.0 };
        let held = Band {
            from: line(point(1.0, 2.0)),
            to: line(point(3.0, 5.0)),
            angle: 0.0,
        };
        let mut gauge = Gauge::default();
        gauge.windows.entry(7).or_default().gauge.held = Some(held);
        for (again, left) in [(true, Some(held)), (false, None)] {
            let told = gauge.handle(&mut Unasked, Request::Opened { window: 7, again });
            assert_eq!(told, Ok(Response::Done));
            assert_eq!(gauge.windows[&7].gauge.held, left, "again: {again}");
        }
    }

    const SIDE: f64 = 400.0;
    const WINDOW: u64 = 7;

    /// A page of 400 points, a point a pixel, with the pointer at `at`; nothing snaps.
    struct Page {
        at: [f64; 2],
    }

    impl Reach for Page {
        fn ask(&mut self, query: Query) -> Result<Answer, Failure> {
            const AS_IT_LIES: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            Ok(match query {
                Query::Shows { .. } => Answer::Shows(Some(Shows {
                    document: 1,
                    percent: 100.0,
                    page: 1,
                    pages: 1,
                    device: Some([1.0, 0.0, 0.0, -1.0, 0.0, SIDE]),
                    stage: [0.0, 0.0, SIDE, SIDE],
                    turn: AS_IT_LIES,
                    turn_back: AS_IT_LIES,
                    scale: 1.0,
                    origin: [0.0, 0.0],
                    pointer: Some((self.at, Mods::default())),
                    area: [SIDE, SIDE],
                    display: 1.0,
                    ppi: 72,
                    fit: Some(1.0),
                    limit: 64.0,
                    tilt: None,
                })),
                Query::Settings => Answer::Settings(json!({ "snap": false })),
                Query::Unit => Answer::Unit(Unit::default()),
                query => panic!("asked {query:?}"),
            })
        }
    }

    /// The point of the page at a place of the surface.
    fn on_page([x, y]: [f64; 2]) -> PagePoint {
        PagePoint {
            page: 1,
            x,
            y: SIDE - y,
        }
    }

    fn pointer(guest: &mut dyn Guest, kind: PointerKind, button: PointerButton, at: [f64; 2]) {
        let request = Request::Pointer {
            window: WINDOW,
            tool: String::new(),
            event: PointerEvent {
                kind,
                button: Some(button),
                mods: Mods::default(),
                surface: at,
                page: Some(on_page(at)),
            },
        };
        let replied = guest.handle(&mut Page { at }, request);
        assert!(matches!(replied, Ok(Response::Reply(_))), "{replied:?}");
    }

    fn click(guest: &mut dyn Guest, down: [f64; 2], up: [f64; 2]) {
        pointer(guest, PointerKind::Down, PointerButton::Primary, down);
        pointer(guest, PointerKind::Up, PointerButton::Primary, up);
    }

    /// The pointer over the page at `at`, and whether a press there is the tool's whatever lies there.
    fn says(guest: &mut dyn Guest, at: [f64; 2]) -> (PointerShape, bool) {
        let (window, tool) = (WINDOW, String::new());
        let shape = Request::Shape {
            window,
            tool: tool.clone(),
        };
        let mut ask = |request| guest.handle(&mut Page { at }, request);
        match (ask(shape), ask(Request::Claims { window, tool })) {
            (Ok(Response::Shape(shape)), Ok(Response::Claims(claims))) => (shape, claims),
            other => panic!("{other:?}"),
        }
    }

    /// The gauge's lines, its handle and what it began are its own, whatever lies there; the inside
    /// of its band yields, though the pointer says that a press carries the band.
    #[test]
    fn the_gauge_claims_its_lines_and_what_it_began() {
        use PointerShape::{Cross, EdgeLevel, Hand, Move};
        let [upper, lower, inside, away] = [100.0, 300.0, 200.0, 360.0].map(|y| [200.0, y]);
        let level = || {
            let mut gauge = Gauge::default();
            gauge.windows.entry(WINDOW).or_default().gauge.angle = Some(0.0);
            gauge
        };
        let mut gauge = level();
        assert_eq!(says(&mut gauge, upper), (Cross, false), "nothing measured");
        click(&mut gauge, upper, upper);
        assert_eq!(says(&mut gauge, away), (Cross, true), "between the lines");

        let mut gauge = level();
        let line = |at| GaugeLine {
            at: on_page(at),
            near: 0.0,
        };
        gauge.windows.entry(WINDOW).or_default().gauge.held = Some(Band {
            from: line(upper),
            to: line(lower),
            angle: 0.0,
        });
        assert_eq!(says(&mut gauge, upper), (EdgeLevel, true), "a line");
        assert_eq!(says(&mut gauge, inside), (Move, false), "the inside");
        assert_eq!(says(&mut gauge, away), (Cross, false), "beside the band");
        let along = (0..SIDE as u32).map(|x| says(&mut gauge, [f64::from(x), upper[1]]));
        let handle = along.filter(|(shape, _)| *shape == Hand);
        let handle = Vec::from_iter(handle.map(|(_, claims)| claims));
        assert!(!handle.is_empty() && handle.iter().all(|claims| *claims));

        // From the artwork: the first click, then a direction, where a band of the size hangs.
        let mut gauge = Gauge::default();
        let state = &mut gauge.windows.entry(WINDOW).or_default().gauge;
        (state.angle, state.size) = (None, Some(40.0));
        click(&mut gauge, inside, inside);
        assert_eq!(says(&mut gauge, away), (Cross, true), "a direction sought");
        click(&mut gauge, away, away);
        assert_eq!(says(&mut gauge, upper), (Cross, true), "the band hangs");
    }
}
