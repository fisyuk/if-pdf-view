//! The program's own log, `program.log` in View's folder of logs: what went wrong, never what a
//! person does, and no personal data. It takes the
//! warnings and errors of every crate, by `tracing` and by `log`, the panics, and a line at the
//! start, one of what draws the windows and one at an orderly end.
//!
//! What may pass is a list, not what may not: of View's own crates the message, numbers, booleans
//! and the text fields of [`FIELDS`], every other field by its name; of the crates of [`SPOKEN`] the
//! message; of any other the place in its source, for some put what a person typed into the message.
//! Every text goes through [`ProgramLog::clean`] first.

use std::collections::HashMap;
use std::fmt::{Debug, Write as _};
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use ifpdf_view_commands::timing;
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};

const FILE: &str = "program.log";
/// The one before, once [`FILE`] is over [`MOST`] at a start.
const BEFORE: &str = "program.1.log";
/// The most bytes the file has at a start, and the most a run writes.
const MOST: u64 = 1 << 20;
/// What of [`MOST`] is kept for the panics and the line of the end.
const KEPT: u64 = 16 << 10;
/// The most lines a run writes from one place in the code.
const LINES: u32 = 20;

/// The fields of View's own events that may hold a text.
const FIELDS: [&str; 13] = [
    "error",
    "reason",
    "fault",
    "why",
    "failure",
    "words",
    "code",
    "command",
    "extension",
    "source",
    "version",
    "system",
    "graphics",
];

/// The foreign crates whose messages pass, those that tell of the graphics, the windows and the
/// dialogs; `wgpu` with its own (`wgpu_core`, `wgpu_hal`).
const SPOKEN: [&str; 4] = ["naga", "masonry_winit", "zbus", "rfd"];

/// The log of the process, once it has one.
static LOG: OnceLock<Arc<ProgramLog>> = OnceLock::new();

/// The log of the process: none before [`install`] or where its file could not be opened.
pub(crate) fn current() -> Option<&'static ProgramLog> {
    LOG.get().map(|log| &**log)
}

/// The files of the log in `folder`, the older first.
pub(crate) fn files(folder: &Path) -> Vec<PathBuf> {
    [BEFORE, FILE].map(|name| folder.join(name)).to_vec()
}

/// The subscriber of a debug build and of the tests: the events of `level` and up, or of what
/// `RUST_LOG` says, to stderr alone, and what of `RUST_LOG` could not be read. The toolkit's own
/// (`masonry::app::default_tracing_subscriber`) also writes every event into a new
/// `masonry-*-dense.log` in the temporary folder wherever debug assertions are on, with no way to
/// turn it off, and nobody deletes those files.
#[cfg(any(debug_assertions, test, feature = "testing"))]
pub(crate) fn to_stderr(level: LevelFilter) -> (impl Subscriber, Option<String>) {
    let filter = tracing_subscriber::EnvFilter::builder()
        .with_default_directive(level.into())
        .with_env_var("RUST_LOG");
    let fault = filter.from_env().err().map(|error| error.to_string());
    let shown = tracing_subscriber::fmt::layer()
        .with_target(false)
        .with_writer(std::io::stderr)
        .with_filter(filter.from_env_lossy());
    (tracing_subscriber::registry().with(shown), fault)
}

/// Sets the process's `tracing` subscriber, the toolkit's own (in a debug build [`to_stderr`]) with
/// the log in `folder` over it, the hand-over of the `log` crate's records and the panic hook. No
/// folder: the subscriber alone.
pub(crate) fn install(folder: Option<&Path>) {
    let log = folder.and_then(|folder| {
        let (home, user) = timing::who();
        ProgramLog::open(folder, home, user).map(Arc::new)
    });
    // The levels of `masonry::app::try_init_tracing`.
    #[cfg(debug_assertions)]
    let (below, fault) = to_stderr(LevelFilter::DEBUG);
    #[cfg(not(debug_assertions))]
    let (below, fault) = masonry::app::default_tracing_subscriber(LevelFilter::INFO);
    // One set before stays.
    let _ = match &log {
        Some(log) => tracing::subscriber::set_global_default(over(below, log.clone())),
        None => tracing::subscriber::set_global_default(below),
    };
    if let Some(fault) = fault {
        tracing::error!(error = %fault, "RUST_LOG is not read whole");
    }
    let Some(log) = log else {
        return;
    };
    crate::app::atlas::hand_to(log.clone());
    let _ = LOG.set(log.clone());
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let thread = std::thread::current();
        let place = panic.location().map_or(String::new(), |location| {
            format!("{}:{}", source(location.file()), location.line())
        });
        let message = panic.payload_as_str().unwrap_or("no message");
        log.panicked(thread.name().unwrap_or("no name"), &place, message);
        before(panic);
    }));
}

/// The log's layer over the subscriber `below`, whose events all go on. It says it wants no more than
/// warnings, or every span of the toolkit is made; not where `below` has no such word of its own, for
/// there this one is taken for both.
fn over<S: Subscriber>(below: S, log: Arc<ProgramLog>) -> impl Subscriber + use<S>
where
    Lines: Layer<S>,
{
    let hint = below.max_level_hint().map(|_| LevelFilter::WARN);
    below.with(Lines { log, hint })
}

/// A path of the source as a panic has it, from its crate's folder on: what stands before is a folder
/// of the machine that built it.
fn source(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = path.split('/').collect();
    if let Some(at) = parts.iter().rposition(|part| *part == "src") {
        parts.drain(..at.saturating_sub(1));
    }
    parts.join("/")
}

/// The file, and what a run may still write into it. Several copies of the program write into one:
/// each line is one write at its end, with the process's number.
#[derive(Debug)]
pub(crate) struct ProgramLog {
    path: PathBuf,
    file: File,
    written: AtomicU64,
    /// The lines so far from each place in the code.
    places: Mutex<HashMap<String, u32>>,
    home: String,
    user: String,
}

impl ProgramLog {
    /// The log in `folder`, of the person whose home folder and name are taken out of every text;
    /// none where the system gives no file.
    fn open(folder: &Path, home: String, user: String) -> Option<ProgramLog> {
        std::fs::create_dir_all(folder).ok()?;
        let path = folder.join(FILE);
        if std::fs::metadata(&path).is_ok_and(|file| file.len() > MOST) {
            // Refused where another copy holds it: the lines then go on after the old ones.
            let _ = std::fs::rename(&path, folder.join(BEFORE));
        }
        let file = File::options().append(true).create(true).open(&path).ok()?;
        Some(ProgramLog {
            path,
            file,
            written: AtomicU64::new(0),
            places: Mutex::default(),
            home,
            user,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// A line of the program's own, no event: the start, the graphics, the end.
    pub(crate) fn tell(&self, level: Level, text: &str) {
        self.write(level, &self.clean(text), MOST);
    }

    /// The line of a panic. Only its own place bounds it, so a full log still has it.
    fn panicked(&self, thread: &str, place: &str, message: &str) {
        let (thread, message) = (self.clean(thread), self.clean(message));
        let text = format!("panic in the thread {thread}: {message}");
        self.at(Level::ERROR, place, &text, MOST);
    }

    /// A record of the `log` crate.
    pub(crate) fn record(&self, record: &log::Record<'_>) {
        let level = match record.level() {
            log::Level::Error => Level::ERROR,
            log::Level::Warn => Level::WARN,
            _ => return,
        };
        let module = record.target();
        let text = match speaks(module) {
            true => self.clean(&record.args().to_string()),
            false => String::new(),
        };
        self.at(level, &place(module, record.line()), &text, MOST - KEPT);
    }

    /// A line of the `place` in the code, unless it has had its share; the last one says so.
    fn at(&self, level: Level, place: &str, text: &str, most: u64) {
        let count = {
            let mut places = match self.places.lock() {
                Ok(places) => places,
                Err(poisoned) => poisoned.into_inner(),
            };
            let count = places.entry(place.to_string()).or_default();
            *count = count.saturating_add(1);
            *count
        };
        let last = match count {
            ..LINES => "",
            LINES => " (more from this place are left out)",
            _ => return,
        };
        let colon = if text.is_empty() { "" } else { ": " };
        self.write(level, &format!("{place}{colon}{text}{last}"), most);
    }

    /// One line, if the run has not written `most` bytes with it.
    fn write(&self, level: Level, text: &str, most: u64) {
        let (time, process) = (timing::utc(SystemTime::now()), std::process::id());
        let line = format!("{time} {process} {level} {text}\n");
        let length = line.len() as u64;
        if self.written.fetch_add(length, Ordering::Relaxed) + length > most {
            self.written.fetch_sub(length, Ordering::Relaxed);
            return;
        }
        // A full disk takes no line, and there is nobody to tell.
        let _ = (&self.file).write_all(line.as_bytes());
    }

    /// `text` as it may be written: of an [`ifpdf_view_commands::Error`] the code alone, for its
    /// arguments name files and inks; nothing that stands between quotation marks, as the Debug form
    /// of a text does; one line; without the home folder and the person's name.
    fn clean(&self, text: &str) -> String {
        let text = &text[..code_end(text).unwrap_or(text.len())];
        let text = unquoted(text).replace(['\n', '\r'], " ");
        timing::scrub(&text, &self.home, &self.user)
    }
}

/// Where the code of the first `<code>: <name> = ` ends, a code being words of lower-case letters,
/// digits and hyphens, joined by dots.
fn code_end(text: &str) -> Option<usize> {
    let coded = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    text.match_indices(": ").find_map(|(at, colon)| {
        let name = &text[at + colon.len()..];
        let after = name.trim_start_matches(named);
        let is = text[..at].ends_with(coded) && after.len() < name.len();
        (is && after.starts_with(" = ")).then_some(at)
    })
}

/// `text` without what stands between quotation marks, an escaped one read as part of it; after one
/// that is never closed, without the rest.
fn unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut inside, mut escaped) = (false, false);
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if inside => escaped = true,
            '"' => {
                inside = !inside;
                out.push(c);
            }
            _ if inside => {}
            _ => out.push(c),
        }
    }
    out
}

/// The crate of a module.
fn crate_of(module: &str) -> &str {
    module.split("::").next().unwrap_or(module)
}

/// Whether the crate of `module` is one of View's, those every program of the family shares among
/// them, `ifpdf_window`, the window without a document, too.
fn is_own(module: &str) -> bool {
    let name = crate_of(module);
    [
        "ifpdf_view",
        "ifpdf_page",
        "ifpdf_ui",
        "ifpdf_program",
        "ifpdf_window",
    ]
    .contains(&name)
        || name.starts_with("ifpdf_view_")
}

/// Whether the messages of the foreign crate of `module` pass.
fn speaks(module: &str) -> bool {
    let name = crate_of(module);
    name.starts_with("wgpu") || SPOKEN.contains(&name)
}

fn place(module: &str, line: Option<u32>) -> String {
    match line {
        Some(line) => format!("{module}:{line}"),
        None => module.to_string(),
    }
}

/// The layer that writes the warnings and errors into the log.
struct Lines {
    log: Arc<ProgramLog>,
    hint: Option<LevelFilter>,
}

impl<S: Subscriber> Layer<S> for Lines {
    fn max_level_hint(&self) -> Option<LevelFilter> {
        self.hint
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let of = event.metadata();
        if *of.level() > Level::WARN {
            return;
        }
        let module = of.target();
        let own = is_own(module);
        let mut said = Said {
            log: &self.log,
            own,
            message: String::new(),
            fields: String::new(),
        };
        if own || speaks(module) {
            event.record(&mut said);
        }
        let text = format!("{}{}", said.message, said.fields);
        let place = place(module, of.line());
        self.log.at(*of.level(), &place, text.trim(), MOST - KEPT);
    }
}

/// What an event says: its message and, of View's own, its fields.
struct Said<'a> {
    log: &'a ProgramLog,
    own: bool,
    message: String,
    fields: String,
}

impl Said<'_> {
    fn number(&mut self, field: &Field, value: &dyn Debug) {
        if self.own {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }

    fn text(&mut self, field: &Field, value: &dyn Debug) {
        let name = field.name();
        if name == "message" {
            self.message = self.log.clean(&format!("{value:?}"));
        } else if self.own && FIELDS.contains(&name) {
            let value = self.log.clean(&format!("{value:?}"));
            let _ = write!(self.fields, " {name}={value}");
        } else if self.own {
            let _ = write!(self.fields, " {name}");
        }
    }
}

impl Visit for Said<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.text(field, value);
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        // Not its Debug form, which would stand in quotation marks.
        self.text(field, &format_args!("{value}"));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.number(field, &value);
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.number(field, &value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.number(field, &value);
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        self.number(field, &value);
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.number(field, &value);
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.number(field, &value);
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::Arc;

    use ifpdf_view_commands::{ERROR_CODES, Error};
    use log::Log as _;
    use tracing::level_filters::LevelFilter;
    use tracing::{Level, Subscriber};

    use super::{BEFORE, FILE, LINES, MOST, ProgramLog, is_own, over};
    use crate::app::atlas;

    const HOME: &str = "/home/anna.berg";

    fn folder(name: &str) -> PathBuf {
        let name = format!("ifpdf-view-program-log-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    fn open(folder: &std::path::Path) -> Arc<ProgramLog> {
        let log = ProgramLog::open(folder, HOME.to_string(), "anna.berg".to_string());
        Arc::new(log.expect("a log"))
    }

    /// what a person may send holds no name of a file, an ink or the person, and still
    /// tells what went wrong.
    #[test]
    fn the_log_tells_faults_and_no_names() {
        let folder = folder("lines");
        let log = open(&folder);
        let reader = atlas::Reader::default();
        reader.log.set(log.clone()).expect("the first");
        let ink = Error::new("repeat.no-shape").arg("ink", "Box varnish");
        let quoted = || -> io::Result<()> { Err(io::Error::other("Box \"varnish\" lid")) };
        let below = tracing_subscriber::registry();
        tracing::subscriber::with_default(over(below, log.clone()), || {
            tracing::warn!(path = "/jobs/box.pdf", file = %"box.pdf", shape = ?"box", at = 7, "one");
            tracing::warn!(error = %ink, "two");
            tracing::warn!(error = "no room in /home/anna.berg/jobs", "three");
            tracing::warn!(target: "zbus::connection", name = "box", "four");
            tracing::warn!(target: "winit::seat", "five: Received box");
            tracing::info!("six");
            for _ in 0..=LINES {
                tracing::error!("seven");
            }
        });
        reader.log(
            &log::Record::builder()
                .level(log::Level::Warn)
                .target("wgpu_core::device")
                .args(format_args!("eight"))
                .build(),
        );
        let panic = std::panic::catch_unwind(|| quoted().expect("nine"));
        let panic = panic.expect_err("it panics");
        let panic = panic.downcast_ref::<String>().expect("a message");
        log.panicked("main", "app.rs:1", panic);
        log.tell(Level::INFO, "starts");
        let written = std::fs::read_to_string(folder.join(FILE)).expect("the log");

        let line = |of: &str| {
            let mut lines = written.lines().filter(|line| line.contains(of));
            lines.next().unwrap_or_default().to_string()
        };
        assert!(
            line(": one").ends_with(": one path file shape at=7"),
            "{written}"
        );
        assert!(
            line(": two").ends_with(": two error=repeat.no-shape"),
            "{written}"
        );
        assert!(line(": three").ends_with(": three error=no room in ~/jobs"));
        assert!(line("zbus::connection").ends_with(": four"), "{written}");
        assert!(line("winit::seat").contains(" WARN winit::seat:"));
        assert!(line("wgpu_core::device").ends_with(": eight"), "{written}");
        assert_eq!(written.matches(": seven").count(), LINES as usize);
        assert!(
            line("app.rs:1").contains("nine: Custom { kind: Other,"),
            "{written}"
        );
        assert!(line("INFO").ends_with("INFO starts"), "{written}");
        for name in ["box", "Box", "varnish", "lid", "anna", "five", "six"] {
            assert!(!written.contains(name), "{name} in\n{written}");
        }
        // A code of another shape would bring its arguments along.
        for &code in ERROR_CODES {
            let error = Error::new(code).arg("name", "Box varnish");
            assert_eq!(log.clean(&error.to_string()), code);
        }
        std::fs::remove_dir_all(&folder).expect("cleared");
    }

    /// the warnings of every crate of the program come with their words. The one
    /// crate beside them, the service one, has no name of `ifpdf`.
    #[test]
    fn every_crate_of_view_is_own() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let folders = std::fs::read_dir(crates).expect("the crates");
        let names: Vec<String> = folders
            .map(|folder| folder.expect("a folder"))
            .filter(|folder| folder.path().join("Cargo.toml").exists())
            .map(|folder| folder.file_name().to_string_lossy().replace('-', "_"))
            .filter(|name| name.starts_with("ifpdf"))
            .collect();
        assert!(names.contains(&"ifpdf_view".to_string()), "{names:?}");
        let foreign: Vec<&String> = names.iter().filter(|name| !is_own(name)).collect();
        assert!(foreign.is_empty(), "{foreign:?}");
    }

    /// a log grown over its bound makes room for the next.
    #[test]
    fn a_long_log_becomes_the_one_before() {
        let folder = folder("bound");
        let long = vec![b'x'; MOST as usize + 1];
        std::fs::write(folder.join(FILE), &long).expect("written");
        open(&folder).tell(Level::INFO, "starts");
        let before = std::fs::read(folder.join(BEFORE)).expect("the one before");
        let now = std::fs::read_to_string(folder.join(FILE)).expect("the new one");
        assert!(before == long && now.ends_with("INFO starts\n"), "{now}");
        std::fs::remove_dir_all(&folder).expect("cleared");
    }

    /// the layer takes no line from the subscriber under it, whose own word of the level
    /// is the word of both.
    #[test]
    fn the_layer_keeps_the_level_below() {
        let folder = folder("level");
        let log = open(&folder);
        let plain = over(tracing_subscriber::registry(), log.clone());
        assert_eq!(Subscriber::max_level_hint(&plain), None);
        let informs = {
            use tracing_subscriber::layer::SubscriberExt as _;
            tracing_subscriber::registry().with(LevelFilter::INFO)
        };
        let informs = over(informs, log);
        assert_eq!(informs.max_level_hint(), Some(LevelFilter::INFO));
        std::fs::remove_dir_all(&folder).expect("cleared");
    }
}
