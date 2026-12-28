//! The small program of the tests of the installation,
//! and of the trial packages whose program does not start. By its first
//! argument it is the helper, the setup, or answers `--version`; else it is a program made of
//! View without a window: it looks, takes the files to open again, gives the mark, and ends.
//!
//! What it is stands behind its own bytes, or, where a bundle's seal allows none, in the bundle's
//! resources: [`Trial`]. Without any it ends at once.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ifpdf_view_updates::replace::{self, ARGUMENT, Failed, Limits, Mark, Os, Own, Started};
use ifpdf_view_updates::running::Running;
use ifpdf_view_updates::{Asked, Build, System, from_hex, signed};
use serde::{Deserialize, Serialize};

/// The last bytes of a program that carries its [`Trial`], after its length in 8 bytes.
const MAGIC: &[u8; 8] = b"trial140";

/// What one copy of the program is.
#[derive(Serialize, Deserialize)]
struct Trial {
    version: String,
    number: u32,
}

/// The file `settings.json` of the test's folder, the nearest one above the program. `state`,
/// `cache` and `starts` lie in that folder, and in `made` what a setup installs.
#[derive(Deserialize)]
struct Settings {
    /// The public half, in hex.
    key: String,
    system: String,
    /// What the program does when a helper waits for it: `mark`, `end`, `old-mark`, `late`,
    /// `late-end`, `twice`, `no-mark`.
    does: String,
    /// The helper is gone at the start of the new version.
    dies: bool,
    /// The helper's limits, in milliseconds.
    end: u64,
    mark: u64,
    /// A setup: `well`, `nothing`, `zero`, `half`, `hang`.
    setup: String,
}

/// One line of the file `starts`.
#[derive(Serialize)]
struct Start<'a> {
    version: &'a str,
    /// The files to open again, as they stood.
    files: Option<String>,
    /// The code of the failure it told.
    told: Option<String>,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let first = arguments.first().map(String::as_str);
    let Ok(file) = std::env::current_exe().and_then(real) else {
        return ExitCode::FAILURE;
    };
    if first == Some("--version") {
        println!(
            "{}",
            read(&file).map_or_else(String::new, |trial| trial.version)
        );
        return ExitCode::SUCCESS;
    }
    let settings = |folder: &Path| {
        let text = std::fs::read(folder.join("settings.json")).ok()?;
        let settings: Settings = serde_json::from_slice(&text).ok()?;
        Some((folder.to_path_buf(), settings))
    };
    let Some((root, settings)) = file.ancestors().skip(1).find_map(settings) else {
        return ExitCode::SUCCESS;
    };
    if first == Some("/S") {
        return set_up(&root, &settings, arguments.last());
    }
    let Some(trial) = read(&file) else {
        return ExitCode::SUCCESS;
    };
    match run(&root, &settings, &trial, &file, &arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The path as the system has it; Windows' own form of it is not what a setup takes.
fn real(file: PathBuf) -> io::Result<PathBuf> {
    match cfg!(windows) {
        true => Ok(file),
        false => file.canonicalize(),
    }
}

fn read(file: &Path) -> Option<Trial> {
    let beside = file
        .parent()?
        .with_file_name("Resources")
        .join("trial.json");
    if let Ok(text) = std::fs::read(beside) {
        return serde_json::from_slice(&text).ok();
    }
    let mut file = File::open(file).ok()?;
    let mut tail = [0; 16];
    file.seek(SeekFrom::End(-16)).ok()?;
    file.read_exact(&mut tail).ok()?;
    let length = u64::from_le_bytes(tail[..8].try_into().ok()?);
    if &tail[8..] != MAGIC {
        return None;
    }
    file.seek(SeekFrom::End(-16 - i64::try_from(length).ok()?))
        .ok()?;
    let mut text = Vec::new();
    file.take(length).read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// A start as macOS makes it: a moment
/// after the call, and none when the process that asked has ended by then.
struct Late {
    due: Instant,
    place: PathBuf,
    program: PathBuf,
    started: Option<io::Result<Box<dyn Started>>>,
}

impl Started for Late {
    fn answered(&mut self) -> bool {
        if self.started.is_none() && Instant::now() >= self.due {
            self.started = Some(replace::Direct.start(&self.place, &self.program));
        }
        self.started.is_some()
    }

    fn ended(&mut self) -> bool {
        self.answered();
        match &mut self.started {
            None => false,
            Some(Ok(started)) => started.ended(),
            Some(Err(_)) => true,
        }
    }

    fn end(&mut self) {
        if let Some(Ok(started)) = &mut self.started {
            started.end();
        }
    }

    fn why(&self) -> Option<String> {
        let refused = self.started.as_ref()?.as_ref().err()?;
        Some(refused.to_string())
    }
}

/// Ends this process at once, with nothing written. By a kill and not by an abort: macOS shows a
/// person a crash report for each abort.
fn die() -> ! {
    #[cfg(unix)]
    {
        use rustix::process::{Signal, getpid, kill_process};
        if kill_process(getpid(), Signal::KILL).is_ok() {
            loop {
                std::thread::park();
            }
        }
    }
    std::process::abort()
}

/// The start of the program, or its death in between.
struct Starts {
    dies: bool,
}

impl Os for Starts {
    fn start(&self, place: &Path, program: &Path) -> io::Result<Box<dyn Started>> {
        if self.dies {
            die();
        }
        if cfg!(target_os = "macos") {
            return Ok(Box::new(Late {
                due: Instant::now() + Duration::from_millis(100),
                place: place.to_path_buf(),
                program: program.to_path_buf(),
                started: None,
            }));
        }
        replace::Direct.start(place, program)
    }

    fn set_version(&self, key: &str, version: &str) -> io::Result<()> {
        std::fs::write(key, version)
    }
}

fn run(
    root: &Path,
    settings: &Settings,
    trial: &Trial,
    file: &Path,
    arguments: &[String],
) -> Result<(), String> {
    let keys = [from_hex(&settings.key).ok_or("no key")?];
    let (state, cache) = (root.join("state"), root.join("cache"));
    let own = Own {
        asked: Asked {
            product: "trial",
            channel: "tests",
            system: System::named(&settings.system).ok_or("no system")?,
            version: &trial.version,
            number: trial.number,
            language: "en",
        },
        keys: &keys,
        file,
        state: &state,
        cache: &cache,
    };
    let limits = Limits {
        end: Duration::from_millis(settings.end),
        mark: Duration::from_millis(settings.mark),
        alone: Duration::from_millis(500),
        free: Duration::from_millis(500),
        setup: Duration::from_millis(3000),
        ..Limits::default()
    };
    match (arguments.first().map(String::as_str), arguments.get(1)) {
        (Some(ARGUMENT), Some(plan)) => {
            let os = Starts {
                dies: settings.dies,
            };
            let (input, output) = (io::stdin(), io::stdout());
            replace::finish(Path::new(plan), &own, &os, &limits, input, output)
                .map_err(|error| error.to_string())
        }
        // The press of a program that is killed in the middle of it.
        (Some("press"), Some(text)) => {
            let text = std::fs::read(text).map_err(|error| error.to_string())?;
            let of = signed::read(&text, &keys, &own.asked).map_err(|error| error.to_string())?;
            let pressed = replace::prepare(&own, &of, None, &limits, &Default::default());
            // On Windows the staging is over in a moment: the end of this process comes from outside.
            let _pressed = pressed.map_err(|error| error.to_string())?;
            wait_for(&root.join("release"), false);
            Ok(())
        }
        (Some("hold"), _) => {
            let _running = Running::begin(&state);
            wait_for(&root.join("held"), true);
            wait_for(&root.join("release"), false);
            Ok(())
        }
        _ => {
            start(root, settings, &own);
            Ok(())
        }
    }
}

/// Writes the file `path` when `make`, else waits until somebody has: a minute at the most.
fn wait_for(path: &Path, make: bool) {
    if make {
        let _ = std::fs::write(path, b"");
        return;
    }
    for _ in 0..1200 {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A start, in the order of View's own.
fn start(root: &Path, settings: &Settings, own: &Own<'_>) {
    let running = Running::begin(own.state);
    let rest = replace::look(own, &running);
    let wanted = Mark::wanted(own);
    let list = own.state.join(replace::REOPEN);
    let files = std::fs::read_to_string(&list).ok();
    let files = files.filter(|files| !files.is_empty() && !running.late());
    if files.is_some() {
        let _ = std::fs::write(&list, b"");
    }
    let build = Build::new(own.asked.version, own.asked.number);
    let failed = build.and_then(|build| Failed::kept(own.state, &build));
    let mut failed = failed.filter(|failed| !failed.shown);
    if let Some(failed) = &mut failed {
        failed.show(own.state);
    }
    let line = Start {
        version: own.asked.version,
        files,
        told: failed.map(|failed| failed.code),
    };
    let mut starts = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("starts"))
        .expect("the test's folder");
    let line = serde_json::to_string(&line).expect("plain fields");
    writeln!(starts, "{line}").expect("the test's folder");

    if let Some(wanted) = wanted {
        match settings.does.as_str() {
            "end" => return,
            "old-mark" => {
                let old = own.state.join(replace::STARTED);
                let mark = std::fs::read_to_string(own.state.join(replace::WANTED));
                let mark: Option<serde_json::Value> =
                    mark.ok().and_then(|mark| serde_json::from_str(&mark).ok());
                if let Some(mut mark) = mark {
                    mark["try"] = "0".repeat(32).into();
                    let _ = std::fs::write(old, mark.to_string());
                }
                std::thread::sleep(Duration::from_secs(60));
                return;
            }
            // It is slow with its mark, and has begun to wait for the helper's end already.
            "no-mark" => {
                if let Some(rest) = rest {
                    rest.clear(&Limits::default());
                }
                return;
            }
            "late" => wait_for(&root.join("release"), false),
            "late-end" => return wait_for(&root.join("release"), false),
            "twice" => {
                let second = std::process::Command::new(own.file).arg("hold").spawn();
                drop(second.expect("a second copy"));
                wait_for(&root.join("held"), false);
                return;
            }
            _ => {}
        }
        wanted.answer(own.state);
    }
    if let Some(rest) = rest {
        rest.clear(&Limits::default());
    }
}

/// The setup: over the folder of its last argument, by one rename as the real one.
fn set_up(root: &Path, settings: &Settings, last: Option<&String>) -> ExitCode {
    let folder = last.and_then(|last| last.strip_prefix("/D="));
    let program = root.join("made/trial.exe");
    let (Some(folder), Ok(program)) = (folder, std::fs::read(program)) else {
        return ExitCode::FAILURE;
    };
    let to = Path::new(folder).join("trial.exe");
    let mut fresh = to.clone().into_os_string();
    fresh.push(".new");
    match settings.setup.as_str() {
        "nothing" => {}
        "zero" => drop(File::create(&to)),
        "half" | "hang" => {
            if settings.setup == "half" {
                let _ = std::fs::write(&fresh, &program[..program.len() / 2]);
            }
            std::thread::sleep(Duration::from_secs(60));
        }
        _ => {
            let written = std::fs::write(&fresh, &program);
            if written.and_then(|()| std::fs::rename(&fresh, &to)).is_err() {
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}
