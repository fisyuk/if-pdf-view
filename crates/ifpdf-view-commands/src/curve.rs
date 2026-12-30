//! The way Curve of Simulate Flexo: a curve
//! of the press loaded from a file, chosen by the system's dialog or dropped on the window. The
//! file is read by a job of the session, one at a time: a dead network folder must not hold the
//! window. It is looked after once after the start and at each focus of a document window, while
//! Curve is in effect and Simulate Flexo is some window's tool; what the look finds is said under
//! the graph, and the print changes by Read Again alone.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ifpdf_view_qc::{CURVE_BYTES, Curve, Curved, DOT, Flexo, Of, Refused};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::breaks::percent;
use super::flexo::FLEXO;
use super::quality::{self, run};
use super::{RunContext, Session, WindowId, WindowRequest};
use crate::jobs::{Job, JobHandle, Jobs};
use crate::registry::{Command, CommandId, NoOutput, Spec};
use crate::{Error, Registrar};

/// `flexo.way`: what the print is simulated by, Numbers or Curve.
pub const FLEXO_WAY: CommandId = CommandId::new("flexo.way");
/// `flexo.curve`: loads a curve file; without a path it asks by the system's dialog.
pub const FLEXO_CURVE: CommandId = CommandId::new("flexo.curve");
/// `flexo.plates`: the print of a `.dgc` file's plates made with its compensation, or without.
pub const FLEXO_PLATES: CommandId = CommandId::new("flexo.plates");
/// `flexo.ink`: the curve of the loaded file a spot ink prints by, or none.
pub const FLEXO_INK: CommandId = CommandId::new("flexo.ink");

/// The extensions of a curve file, for the dialog and a drop, in capitals too.
pub const CURVE_EXTENSIONS: [&str; 5] = ["dgc", "csv", "txt", "acv", "amp"];

/// A curve loaded: its file's path, and the curve as it was read; the curve shown is this one,
/// whatever the file holds now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredCurve {
    pub path: String,
    #[serde(flatten)]
    pub curve: Arc<Curve>,
}

impl StoredCurve {
    /// The file's name without its folder.
    pub fn name(&self) -> String {
        file_name(Path::new(&self.path))
    }
}

/// What a look after the curve's file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveNote {
    /// The file read again gives another curve, or none.
    Changed,
    /// No file there, or it may not be opened.
    Gone,
}

/// A read of a curve file: the curve, or why not; `None`, the file cannot be read.
type Outcome = Result<Curve, Option<Refused>>;

/// A read on its way.
pub(crate) struct CurveRead {
    handle: JobHandle,
    path: PathBuf,
    /// The window of the command that asked.
    window: Option<WindowId>,
    /// Asked by a command, not a look.
    command: bool,
}

/// The way's state in the session: the read on its way, a look due, and
/// what the last look said.
pub(crate) struct CurveState {
    read: Option<CurveRead>,
    look: bool,
    note: Option<CurveNote>,
}

impl CurveState {
    /// At the start a look is due.
    pub(crate) fn new() -> CurveState {
        CurveState {
            read: None,
            look: true,
            note: None,
        }
    }

    /// Whether a read runs.
    pub(crate) fn busy(&self) -> bool {
        self.read.is_some()
    }
}

/// The file's name without its folder, the path where it has none.
fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Reads at most one byte over the limit, so a larger file is refused by its size. An `.amp` file
/// is known by its extension, in capitals too; any other by its bytes.
fn read_file(path: &Path) -> Outcome {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|_| None)?;
    let limit = u64::try_from(CURVE_BYTES).unwrap_or(u64::MAX) + 1;
    file.take(limit).read_to_end(&mut bytes).map_err(|_| None)?;
    let extension = path.extension();
    let tables = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("amp"));
    let read = if tables { Curve::read_amp } else { Curve::read };
    read(&bytes).map_err(Some)
}

/// The refusal of `file`. The reason is the kind alone: the
/// system's text may name the path, which the timing log must not hold.
fn refusal(file: &str, refused: Option<Refused>) -> Error {
    let error = match refused {
        None => Error::new("flexo.read"),
        Some(Refused::Form) => Error::new("flexo.form"),
        Some(Refused::Xml) => Error::new("flexo.xml"),
        Some(Refused::Short) => Error::new("flexo.short"),
        Some(Refused::Line(line)) => Error::new("flexo.line").arg("line", line),
        Some(Refused::Columns(line)) => Error::new("flexo.columns").arg("line", line),
        Some(Refused::Fractions) => Error::new("flexo.fractions"),
        Some(Refused::Damaged) => Error::new("flexo.damaged"),
        Some(Refused::Points) => Error::new("flexo.points"),
        Some(Refused::Many) => Error::new("flexo.many"),
        Some(Refused::Nothing) => Error::new("flexo.nothing"),
    };
    error.arg("file", file)
}

impl Session {
    /// Whether the way chosen is Curve, a curve loaded or not.
    pub fn flexo_by_curve(&self) -> bool {
        self.start.flexo_way == "curve"
    }

    /// The curve loaded, whatever the way.
    pub fn flexo_curve(&self) -> Option<&StoredCurve> {
        self.start.flexo_curve.as_ref()
    }

    /// What the print goes by, as asked: Curve only with a curve loaded. The minimum dot of the
    /// curve is the one the user set, never under the curve's first printing point, the least of
    /// a file with a curve per ink; until set, that point, else 2 %. Prints at and Gain up to are
    /// Simulate Flexo's own settings.
    pub fn flexo(&self) -> Flexo {
        let a = &self.start;
        let (true, Some(stored)) = (self.flexo_by_curve(), &a.flexo_curve) else {
            return Flexo::Numbers(self.flexo_numbers());
        };
        let compensated = a.flexo_plates && stored.curve.compensates();
        let first = stored.curve.least_first(compensated);
        let dot = match a.flexo_curve_dot {
            Some(dot) => dot.max(first),
            None if first > 0 => first,
            None => DOT[0],
        };
        self.curved(stored, compensated, dot, self.flexo_curve_prints())
    }

    /// The print by the curve `stored` and these numbers, with the curves chosen for the spot inks
    /// where the file has one for each ink: whoever asks, the same.
    pub(crate) fn curved(
        &self,
        stored: &StoredCurve,
        compensated: bool,
        dot: u32,
        prints: Option<u32>,
    ) -> Flexo {
        let chosen = stored.curve.per_ink().then_some(&self.start.flexo_inks);
        Flexo::Curve(Curved {
            curve: Arc::clone(&stored.curve),
            compensated,
            dot,
            prints,
            inks: chosen.cloned().unwrap_or_default(),
        })
    }

    /// The curve chosen for the spot ink `name`, whatever file is loaded; the common one until one
    /// is.
    pub(crate) fn flexo_ink(&self, name: &str) -> Of {
        let chosen = self.start.flexo_inks.get(name);
        chosen.copied().unwrap_or_default()
    }

    /// The name of the curve's file while the curve is in effect.
    pub fn flexo_file(&self) -> Option<String> {
        let stored = self.flexo_curve().filter(|_| self.flexo_by_curve())?;
        Some(stored.name())
    }

    /// The curve's file, whatever the way, and the one a read is on.
    pub(crate) fn curve_files(&self) -> impl Iterator<Item = PathBuf> {
        let loaded = (self.flexo_curve()).map(|stored| PathBuf::from(&stored.path));
        let read = self.curve.read.as_ref().map(|read| read.path.clone());
        loaded.into_iter().chain(read)
    }

    /// The file of a command's read on its way.
    pub fn curve_reading(&self) -> Option<String> {
        let read = self.curve.read.as_ref().filter(|read| read.command)?;
        Some(file_name(&read.path))
    }

    /// What the last look after the curve's file found.
    pub fn curve_note(&self) -> Option<CurveNote> {
        self.curve.note
    }

    /// A document window gained the focus: a look after the curve's file is due, taken by the
    /// next poll.
    pub fn focus_gained(&mut self) {
        self.curve.look = true;
    }

    /// Reads the curve file at `path` for a command of `window`, in the place of any read on its
    /// way, whose result is dropped with it. A look it stops is due again: the flag is cleared
    /// by the file loaded, not by the read begun, for a refused file leaves the former one unread.
    pub(crate) fn load_curve(&mut self, window: Option<WindowId>, path: PathBuf, jobs: &Jobs) {
        if let Some(former) = self.curve.read.take() {
            former.handle.stop();
            self.curve.look |= !former.command;
        }
        self.curve.read = Some(spawn(jobs, path, window, true));
    }

    /// Drops a command's read on its way: Numbers chosen, a curve that comes late must not turn
    /// the way back.
    fn drop_curve_read(&mut self) {
        if let Some(read) = self.curve.read.take_if(|read| read.command) {
            read.handle.stop();
        }
    }

    /// Starts the look due, while Curve is in effect and Simulate Flexo is some window's tool,
    /// and no read runs.
    pub(crate) fn start_look(&mut self, jobs: &Jobs) {
        let tool = self.views.values().any(|view| view.check == Some(FLEXO));
        let path = match (&self.start.flexo_curve, self.flexo_by_curve()) {
            (Some(stored), true) => PathBuf::from(&stored.path),
            _ => return,
        };
        if !self.curve.look || !tool || self.curve.read.is_some() {
            return;
        }
        self.curve.look = false;
        self.curve.read = Some(spawn(jobs, path, None, false));
    }

    /// Applies the read that has ended.
    /// A command's curve is loaded, Curve becomes the way, and the window's
    /// message of the tool goes; its refusal is the window's message, the former curve stays. A
    /// look says whether the file still holds the curve shown.
    pub(crate) fn poll_curve(&mut self) -> bool {
        let Some(read) = self.curve.read.take() else {
            return false;
        };
        let Some(result) = read.handle.try_result() else {
            self.curve.read = Some(read);
            return false;
        };
        let outcome = match result {
            Ok(any) => any
                .downcast::<Outcome>()
                .map_or(Err(None), |outcome| *outcome),
            Err(_) => Err(None),
        };
        let path = read.path.to_string_lossy().into_owned();
        if !read.command {
            let shown = self.start.flexo_curve.as_ref().map(|stored| &*stored.curve);
            self.curve.note = match outcome {
                Ok(curve) if shown == Some(&curve) => None,
                Ok(_) | Err(Some(_)) => Some(CurveNote::Changed),
                Err(None) => Some(CurveNote::Gone),
            };
            return true;
        }
        let message = (read.window).and_then(|window| self.views.get_mut(&window));
        match outcome {
            Err(refused) => {
                if let Some(view) = message {
                    view.message = Some(refusal(&file_name(&read.path), refused));
                }
            }
            Ok(curve) => {
                if let Some(view) = message {
                    view.message
                        .take_if(|error| error.code.starts_with("flexo."));
                }
                let same = self.flexo_curve().is_some_and(|stored| stored.path == path);
                let stored = StoredCurve {
                    path,
                    curve: Arc::new(curve),
                };
                // Just read: no look is due, and `start_look` of this poll comes after.
                self.curve.look = false;
                self.curve.note = None;
                self.set_marks(|a| {
                    a.flexo_way = "curve".to_string();
                    a.flexo_curve = Some(stored.clone());
                    if !same {
                        a.flexo_curve_dot = None;
                    }
                });
            }
        }
        true
    }

    /// Sets the minimum dot of the way Curve, refused under the curve's first printing point.
    pub(crate) fn set_curve_dot(&mut self, curved: &Curved, tenths: u32) -> Result<(), Error> {
        let first = curved.curve.least_first(curved.compensated);
        if tenths < first {
            let file = self
                .flexo_curve()
                .map(StoredCurve::name)
                .unwrap_or_default();
            return Err(Error::new("flexo.first")
                .arg("file", file)
                .arg("least", percent(first)));
        }
        self.set_marks(|a| a.flexo_curve_dot = Some(tenths));
        Ok(())
    }
}

/// Spawns a read of `path`.
fn spawn(jobs: &Jobs, path: PathBuf, window: Option<WindowId>, command: bool) -> CurveRead {
    let at = path.clone();
    let handle = jobs.spawn(Job::new(move |_| Ok(Box::new(read_file(&at)))));
    CurveRead {
        handle,
        path,
        window,
        command,
    }
}

/// A way of the print.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    #[default]
    Numbers,
    Curve,
}

/// The settings of `flexo.way`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaySettings {
    pub way: Way,
}

struct SetWay;

impl Command for SetWay {
    type Settings = WaySettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(FLEXO_WAY)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: WaySettings) -> Result<NoOutput, Error> {
        let session = cx.session();
        if settings.way == Way::Numbers {
            session.drop_curve_read();
        }
        let name = match settings.way {
            Way::Numbers => "numbers",
            Way::Curve => "curve",
        };
        session.set_marks(|a| a.flexo_way = name.to_string());
        quality::done(cx, "flexo.");
        Ok(NoOutput {})
    }
}

/// The settings of `flexo.curve`: the file's path; absent, the system's dialog asks for it.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveSettings {
    #[serde(default)]
    pub path: Option<String>,
}

struct LoadCurve;

impl Command for LoadCurve {
    type Settings = CurveSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(FLEXO_CURVE).application()
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: CurveSettings) -> Result<NoOutput, Error> {
        let window = cx.window();
        let Some(path) = settings.path else {
            if let Some(window) = window {
                cx.request(WindowRequest::OpenFile {
                    window,
                    invocation: run(FLEXO_CURVE, json!({})),
                    key: "path",
                    extensions: &CURVE_EXTENSIONS,
                    several: false,
                });
            }
            return Ok(NoOutput {});
        };
        let (session, jobs) = cx.session_and_jobs();
        session.load_curve(window, PathBuf::from(path), jobs);
        quality::done(cx, "flexo.");
        Ok(NoOutput {})
    }
}

/// The settings of `flexo.plates`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlatesSettings {
    pub compensated: bool,
}

struct SetPlates;

impl Command for SetPlates {
    type Settings = PlatesSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(FLEXO_PLATES)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: PlatesSettings) -> Result<NoOutput, Error> {
        let compensated = settings.compensated;
        cx.session().set_marks(|a| a.flexo_plates = compensated);
        quality::done(cx, "flexo.");
        Ok(NoOutput {})
    }
}

/// The curves an ink may print by: the common one, none, or a process ink's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InkCurve {
    #[default]
    Common,
    None,
    Cyan,
    Magenta,
    Yellow,
    Black,
}

impl InkCurve {
    fn of(self) -> Of {
        match self {
            InkCurve::Common => Of::Common,
            InkCurve::None => Of::None,
            InkCurve::Cyan => Of::Cyan,
            InkCurve::Magenta => Of::Magenta,
            InkCurve::Yellow => Of::Yellow,
            InkCurve::Black => Of::Black,
        }
    }
}

/// The settings of `flexo.ink`: the spot ink's name and its curve.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InkCurveSettings {
    pub ink: String,
    pub curve: InkCurve,
}

struct SetInk;

impl Command for SetInk {
    type Settings = InkCurveSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(FLEXO_INK)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: InkCurveSettings) -> Result<NoOutput, Error> {
        let InkCurveSettings { ink, curve } = settings;
        if Of::process(&ink).is_some() {
            return Err(Error::new("flexo.own").arg("ink", ink));
        }
        let of = curve.of();
        cx.session().set_marks(|a| {
            match of {
                Of::Common => a.flexo_inks.remove(&ink),
                _ => a.flexo_inks.insert(ink.clone(), of),
            };
        });
        quality::done(cx, "flexo.");
        Ok(NoOutput {})
    }
}

/// Registers the way's four commands.
pub(crate) fn register(r: &mut Registrar) -> Result<(), Error> {
    r.command(SetWay)?;
    r.command(LoadCurve)?;
    r.command(SetPlates)?;
    r.command(SetInk)
}

/// `check.dot`: the application's minimum dot, the press's:
/// Highlight Break and Simulate Flexo both read it, so it is the core's, not an extension's.
pub const CHECK_DOT: CommandId = CommandId::new("check.dot");

/// A minimum dot in tenths of a percent made one of those there are: 0, which marks nothing, or
/// 0.4 to 50 %. From 0.4 to 0.7 % no sample lies under it, but Simulate Flexo has its gain there.
///
pub(crate) fn clamp_dot(tenths: u32) -> u32 {
    let [_, least, most] = DOT;
    if tenths == 0 {
        0
    } else {
        tenths.clamp(least, most)
    }
}

impl Session {
    /// The minimum dot in tenths of a percent, one for the application: that of the way of
    /// Simulate Flexo in effect.
    pub fn minimum_dot(&self) -> u32 {
        match self.flexo() {
            Flexo::Curve(curved) => curved.dot,
            Flexo::Numbers(_) => self.start.minimum_dot,
        }
    }
}

/// The settings of `check.dot`: the minimum dot in percent, rounded to a tenth, then 0 or within
/// 0.4 to 50.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DotSettings {
    pub percent: f64,
}

/// `check.dot`: one for the application, so it needs no window.
struct SetDot;

impl Command for SetDot {
    type Settings = DotSettings;
    type Output = NoOutput;

    fn spec(&self) -> Spec {
        Spec::new(CHECK_DOT)
    }

    fn run(&self, cx: &mut RunContext<'_>, settings: DotSettings) -> Result<NoOutput, Error> {
        // A float cast to an integer saturates: a negative number is 0.
        let tenths = clamp_dot((settings.percent * 10.0).round() as u32);
        let session = cx.session();
        match session.flexo() {
            Flexo::Curve(curved) => session.set_curve_dot(&curved, tenths)?,
            Flexo::Numbers(_) => session.set_marks(|a| a.minimum_dot = tenths),
        }
        quality::done(cx, "flexo.");
        Ok(NoOutput {})
    }
}

/// Registers `check.dot` with the core, whichever of Highlight Break and Simulate Flexo is on.
pub(crate) fn register_dot(r: &mut Registrar) -> Result<(), Error> {
    r.command(SetDot)
}
