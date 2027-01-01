//! The installation in the place of the running program, with the small program of
//! `src/bin/update-trial.rs` as the program, its helper and its setup.
//! On each system its own package: a disk
//! image of a bundle, a setup, an archive.

mod common;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{Folder, KEY, description, public, sign};
use ifpdf_view_updates::replace::{self, FAILED, Limits, Own, REOPEN, STARTED, WANTED};
use ifpdf_view_updates::running::{self, Running};
use ifpdf_view_updates::{
    Asked, Description, Error, Package, Program, Signed, Stop, System, hex, signed,
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

#[cfg(target_os = "macos")]
const SYSTEM: System = System::MacosUniversal;
#[cfg(target_os = "windows")]
const SYSTEM: System = System::WindowsX64;
#[cfg(target_os = "linux")]
const SYSTEM: System = System::LinuxX64Archive;

/// The program's own file name, as the installed copy has it.
const NAME: &str = if cfg!(windows) { "trial.exe" } else { "trial" };
/// What stands at the place: the bundle, the program, the archive's folder.
const PLACE: &str = match SYSTEM {
    System::MacosUniversal => "Trial 1.app",
    System::WindowsX64 => NAME,
    _ => "trial 1",
};
/// The list of files the program writes at the press.
const LIST: &str = r#"{"files":["/a/label.pdf"]}"#;
const OLD: &str = "0.1.0";
const NEW: &str = "0.2.0";
/// The same version as its own build names itself, with the commit the signed text has not.
const NEW_RUNS: &str = "0.2.0+0123abc";

/// One installed program and the package of its next version.
struct Stand {
    root: PathBuf,
    of: Signed,
    /// SHA-256 of the two programs.
    old: String,
    new: String,
    _folder: Folder,
}

/// The two programs and the package of the new one, made once for all the tests.
struct Made {
    /// Holds `old`, `new` and `package`.
    folder: PathBuf,
}

impl Made {
    fn get() -> &'static Made {
        static MADE: OnceLock<Made> = OnceLock::new();
        MADE.get_or_init(|| {
            // Beside the tests' executable: nothing is deleted at the end of a process.
            let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("replace");
            let _ = std::fs::remove_dir_all(&folder);
            install(&folder.join("old").join(PLACE), OLD, 1);
            install(&folder.join("new").join(PLACE), NEW_RUNS, 2);
            pack(&folder.join("new"), &folder.join("package"));
            Made { folder }
        })
    }

    fn of(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }
}

impl Stand {
    /// `does`: what the new version does at its start; `more`: other settings of the program.
    fn new(does: &str, more: Value) -> Stand {
        let made = Made::get();
        let folder = Folder::new();
        // The form Windows gives is not one a setup takes.
        let root = match cfg!(windows) {
            true => folder.0.clone(),
            false => std::fs::canonicalize(&folder.0).unwrap(),
        };
        for name in ["state", "app", "made"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let mut settings = json!({
            "key": hex(&public(KEY)), "system": SYSTEM.name(),
            "does": does, "dies": false, "end": 30_000, "mark": 30_000, "setup": "well",
        });
        for (name, value) in more.as_object().unwrap() {
            settings[name] = value.clone();
        }
        std::fs::write(root.join("settings.json"), settings.to_string()).unwrap();
        let place = root.join("app").join(PLACE);
        copy(&made.of("old").join(PLACE), &place);
        if cfg!(windows) {
            copy(&made.of("new").join(PLACE), &root.join("made").join(PLACE));
        }

        let new = std::fs::read(program(&made.of("new").join(PLACE))).unwrap();
        let bytes = std::fs::read(made.of("package")).unwrap();
        let sha256 = hex(&Sha256::digest(&bytes));
        let name = if cfg!(windows) {
            "setup.exe"
        } else {
            "package"
        };
        let description = Description {
            format: 1,
            product: "trial".to_string(),
            channel: "tests".to_string(),
            system: SYSTEM.name().to_string(),
            version: NEW.to_string(),
            number: 2,
            day: "2026-12-23".to_string(),
            needs: None,
            file: Package {
                path: format!("trial/{name}"),
                size: bytes.len() as u64,
                sha256: sha256.clone(),
            },
            program: Program {
                size: new.len() as u64,
                sha256: hex(&Sha256::digest(&new)),
            },
            ostree: None,
            news: Vec::new(),
        };
        let lies = root.join("cache/updates").join(&sha256[..16]);
        std::fs::create_dir_all(&lies).unwrap();
        std::fs::write(lies.join(name), bytes).unwrap();
        let mut stand = Stand {
            of: common::signed(&common::description(NEW, 2, b"")),
            new: description.program.sha256.clone(),
            old: sum(&program(&place)),
            root,
            _folder: folder,
        };
        stand.describe(&description);
        stand
    }

    fn describe(&mut self, description: &Description) {
        let text = sign(KEY, &serde_json::to_vec(description).unwrap());
        std::fs::write(self.root.join("signed"), &text).unwrap();
        self.of = signed::read(&text, &[public(KEY)], &ASKED).unwrap();
    }

    fn place(&self) -> PathBuf {
        self.root.join("app").join(PLACE)
    }

    fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    fn exchange(&self) -> PathBuf {
        self.root.join("cache/updates/exchange")
    }

    /// The new version beside the old one.
    #[cfg(unix)]
    fn staged(&self) -> PathBuf {
        let items = std::fs::read_dir(self.root.join("app")).unwrap();
        let mut items = items.map(|item| item.unwrap().path());
        items.find(|path| *path != self.place()).unwrap()
    }

    /// The press in this test, which stands for the old version.
    fn prepare(&self) -> Result<replace::Pressed, Error> {
        self.prepare_until(&Stop::new())
    }

    fn prepare_until(&self, stop: &Stop) -> Result<replace::Pressed, Error> {
        let own = Own {
            asked: ASKED,
            keys: &[public(KEY)],
            file: &program(&self.place()),
            state: &self.state(),
            cache: &self.root.join("cache"),
        };
        let key = cfg!(windows).then(|| replace::Uninstall {
            key: self.root.join("key").to_str().unwrap().to_string(),
            version: OLD.to_string(),
        });
        replace::prepare(&own, &self.of, key, &Limits::default(), stop)
    }

    /// The whole press, with `between` before the program ends.
    fn press(&self, between: impl FnOnce()) {
        let running = Running::begin(&self.state());
        assert!(running.alone());
        let pressed = self.prepare().unwrap();
        std::fs::write(self.state().join(REOPEN), LIST).unwrap();
        let pipe = pressed.go().unwrap();
        between();
        drop((running, pipe));
        self.settle();
    }

    /// Waits until `there`.
    fn wait(&self, what: &str, there: impl Fn() -> bool) {
        let until = Instant::now() + HUNG;
        while !there() {
            assert!(Instant::now() < until, "waited for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One more start of the program that stands.
    fn start(&self) {
        let mut program = Command::new(program(&self.place()));
        assert!(program.status().unwrap().success());
    }

    /// Waits for the end of the helper and of every program of the test.
    fn settle(&self) {
        let free = |path: PathBuf| match File::options().write(true).open(path) {
            Ok(lock) => lock.try_lock().is_ok(),
            Err(_) => true,
        };
        let until = Instant::now() + HUNG;
        let mut quiet = 0;
        // The helper gives its lock up a moment after the program it starts may take its own.
        while quiet < 5 {
            assert!(Instant::now() < until, "something still runs");
            let locks = [running::FILE, running::LATE].map(|name| self.state().join(name));
            let all =
                free(self.exchange().join("helper.lock")) & locks.map(free).iter().all(|f| *f);
            quiet = if all { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    /// The starts so far: the version, the files it opened, the failure it told.
    fn starts(&self) -> Vec<(String, bool, Option<String>)> {
        let lines = std::fs::read_to_string(self.root.join("starts")).unwrap_or_default();
        let lines = lines.lines().map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            let text = |name: &str| line[name].as_str().map(str::to_string);
            let files = text("files");
            assert!(files.as_deref().is_none_or(|files| files == LIST));
            (text("version").unwrap(), files.is_some(), text("told"))
        });
        lines.collect()
    }

    /// Nothing is left of an installation, but what a start after it finds and passes over.
    fn assert_clean(&self, case: &str) {
        assert_eq!(names(&self.root.join("app")), [PLACE], "{case}");
        assert_eq!(names(&self.exchange()), ["helper.lock"], "{case}");
        for name in [WANTED, STARTED] {
            assert!(!self.state().join(name).exists(), "{case}: {name}");
        }
        let list = std::fs::metadata(self.state().join(REOPEN));
        assert!(list.is_ok_and(|list| list.len() == 0), "{case}");
    }
}

/// When a wait counts as hung. An installation puts each of its files on the disk, and all tests of
/// this file do so at once: on a machine whose disk is busy with others a minute was too short.
const HUNG: Duration = Duration::from_secs(600);

const ASKED: Asked<'static> = Asked {
    product: "trial",
    channel: "tests",
    system: SYSTEM,
    version: OLD,
    number: 1,
    language: "en",
};

/// What stands in `folder`, in order.
fn names(folder: &Path) -> Vec<String> {
    let list = std::fs::read_dir(folder).unwrap();
    let names = list.map(|item| item.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

fn sum(file: &Path) -> String {
    hex(&Sha256::digest(std::fs::read(file).unwrap()))
}

/// The program's file in what stands at `place`.
fn program(place: &Path) -> PathBuf {
    match SYSTEM {
        System::MacosUniversal => place.join("Contents/MacOS").join(NAME),
        System::WindowsX64 => place.to_path_buf(),
        _ => place.join(NAME),
    }
}

/// Runs a tool of the system, which must succeed.
#[cfg(unix)]
fn tool(command: &mut Command) {
    let ended = command.output().unwrap();
    assert!(ended.status.success(), "{command:?}: {ended:?}");
}

/// The file or the folder `from` with all it holds as `to`.
fn copy(from: &Path, to: &Path) {
    #[cfg(unix)]
    tool(Command::new("cp").arg("-R").args([from, to]));
    #[cfg(windows)]
    std::fs::copy(from, to).unwrap();
}

/// The small program of the version at `place`.
fn install(place: &Path, version: &str, number: u32) {
    let to = program(place);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_update-trial"), &to).unwrap();
    let text = json!({ "version": version, "number": number }).to_string();
    #[cfg(target_os = "macos")]
    {
        let resources = place.join("Contents/Resources");
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(resources.join("trial.json"), text).unwrap();
        let info = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
            <key>CFBundleExecutable</key><string>{NAME}</string>
            <key>CFBundleIdentifier</key><string>app.ifpdf.view.trial</string>
            <key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#
        );
        std::fs::write(place.join("Contents/Info.plist"), info).unwrap();
        let mut seal = Command::new("codesign");
        tool(seal.args(["--force", "--sign", "-"]).arg(place));
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::io::Write as _;
        let mut file = File::options().append(true).open(&to).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.write_all(&(text.len() as u64).to_le_bytes()).unwrap();
        file.write_all(b"trial140").unwrap();
    }
}

/// The package of what the folder `made` holds, made by the command that makes a real one;
/// by `hdiutil` where this macOS has no such command. `hdiutil create` failed now and then on a busy
/// Mac; without `-quiet` it says why.
#[cfg(target_os = "macos")]
fn pack(made: &Path, package: &Path) {
    let image = package.with_extension("dmg");
    let mut create = Command::new("diskutil");
    create.args(["image", "create", "from", "--format", "UDZO"]);
    let ended = create.arg(made).arg(&image).output().unwrap();
    if !ended.status.success() {
        eprintln!("{create:?}: {ended:?}");
        let _ = std::fs::remove_file(&image);
        let mut create = Command::new("hdiutil");
        create.args(["create", "-format", "UDZO", "-srcfolder"]);
        tool(create.arg(made).arg(&image));
    }
    std::fs::rename(image, package).unwrap();
}

/// The setup is the small program too, which installs what the test's own folder `made` holds.
#[cfg(target_os = "windows")]
fn pack(_made: &Path, package: &Path) {
    std::fs::copy(env!("CARGO_BIN_EXE_update-trial"), package).unwrap();
}

#[cfg(target_os = "linux")]
fn pack(made: &Path, package: &Path) {
    let zip =
        flate2::write::GzEncoder::new(File::create(package).unwrap(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(zip);
    archive
        .append_dir_all("trial-0.2.0", made.join(PLACE))
        .unwrap();
    archive.into_inner().unwrap().finish().unwrap();
}



fn check(case: &str, stand: &Stand, stands: &str, starts: &[(&str, bool, Option<&str>)]) {
    // The helper ends once the system has started the program, which takes its lock only later: on a
    // busy machine that moment without a lock is longer than what counts as quiet.
    stand.wait(&format!("{case}: the starts"), || {
        stand.starts().len() >= starts.len()
    });
    stand.settle();
    let all = stand.starts();
    let all: Vec<_> = (all.iter())
        .map(|(version, files, told)| (version.as_str(), *files, told.as_deref()))
        .collect();
    assert_eq!(all, starts, "{case}");
    let sum = sum(&program(&stand.place()));
    let which = if sum == stand.old { OLD } else { NEW_RUNS };
    assert!(
        sum == stand.old || sum == stand.new,
        "{case}: another program stands"
    );
    assert_eq!(which, stands, "{case}");
    stand.start();
    assert_eq!(
        stand.starts().last(),
        Some(&(stands.to_string(), false, None)),
        "{case}"
    );
    stand.assert_clean(case);
}

/// A failed press: the old version stands and was started once, with the files and the reason.
fn failed(case: &str, stand: &Stand, new_starts: bool, code: &str) {
    let new = [(NEW_RUNS, true, None)];
    let old = [(OLD, true, Some(code))];
    let starts = [&new[..usize::from(new_starts)], &old].concat();
    check(case, stand, OLD, &starts);
}

#[test]
fn all_well() {
    let stand = Stand::new("mark", json!({}));
    stand.press(|| {});
    // The new version's own work, before any other start: the helper is deleted too.
    assert_eq!(names(&stand.exchange()), ["helper.lock"]);
    check("well", &stand, NEW_RUNS, &[(NEW_RUNS, true, None)]);
    let package = stand.root.join("cache/updates");
    assert_eq!(
        std::fs::read_dir(package).unwrap().count(),
        1,
        "the exchange folder alone"
    );
}

#[test]
fn the_new_version_ends_at_once() {
    let stand = Stand::new("end", json!({}));
    stand.press(|| {});
    failed("ends", &stand, true, "update.start");
}

/// The mark of an earlier try, of the same version, is none.
#[test]
fn no_mark() {
    let stand = Stand::new("old-mark", json!({ "mark": 4000 }));
    stand.press(|| {});
    failed("no mark", &stand, true, "update.start");
}

/// The new version waits for the helper's end already and gives no mark: the helper has all it
/// needs for the way back.
#[test]
fn the_way_back_under_a_new_version_that_waits() {
    let stand = Stand::new("no-mark", json!({ "mark": 4000 }));
    stand.press(|| {});
    failed("waits", &stand, true, "update.start");
}

/// The new version leaves the folder alone while a helper is at work, up to its limit, and leaves
/// what another press has staged there even when the lock is free. What a helper that died after
/// the mark leaves is its own to clear.
#[test]
fn what_is_not_its_own_stays() {
    let stand = Stand::new("mark", json!({}));
    let pressed = stand.prepare().unwrap();
    let new = Own {
        asked: Asked {
            version: NEW_RUNS,
            number: 2,
            ..ASKED
        },
        keys: &[public(KEY)],
        file: &program(&stand.place()),
        state: &stand.state(),
        cache: &stand.root.join("cache"),
    };
    let look = || replace::look(&new, &Running::begin(&stand.state())).unwrap();
    let there = || [stand.exchange(), stand.root.join("app")].map(|folder| names(&folder));
    let all = there();
    assert!(all[0].len() > 2, "{all:?}");
    let limits = Limits {
        helper: Duration::from_millis(300),
        ..Limits::default()
    };
    let asked = Instant::now();
    look().clear(&limits);
    assert!(asked.elapsed() < Duration::from_secs(60), "it waited on");
    assert_eq!(there(), all, "at work");

    let [rest, answered] = [look(), look()];
    kill(pressed.helper().unwrap());
    stand.settle();
    rest.clear(&Limits::default());
    assert_eq!(there(), all, "another press");

    // The plan holds the mark's fields among its own.
    let started = stand.state().join(STARTED);
    std::fs::copy(stand.exchange().join(replace::PLAN), &started).unwrap();
    std::fs::write(stand.exchange().join(REOPEN), LIST).unwrap();
    answered.clear(&Limits::default());
    assert_eq!(there(), [["helper.lock"], [PLACE]], "answered");
    assert!(!started.exists(), "the mark");
}

#[test]
fn the_new_version_cannot_be_started() {
    let mut stand = Stand::new("mark", json!({}));
    if cfg!(windows) {
        // What the setup installs is no program, and is signed as it is.
        let made = stand.root.join("made").join(PLACE);
        std::fs::write(&made, b"no program").unwrap();
        let mut description = (*stand.of).clone();
        description.program.size = 10;
        description.program.sha256 = sum(&made);
        stand.new = sum(&made);
        stand.describe(&description);
    }
    let stand = stand;
    stand.press(|| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let staged = program(&stand.staged());
            std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    });
    let code = if cfg!(windows) {
        "update.refused"
    } else {
        "update.start"
    };
    failed("not started", &stand, false, code);
}

/// Another program than the signed one is found before the program ends, on Windows after the
/// setup; one changed in between is found by the helper.
#[test]
fn another_program() {
    let mut stand = Stand::new("mark", json!({}));
    let signed = (*stand.of).clone();
    let mut other = signed.clone();
    other.program.sha256 = "0".repeat(64);
    stand.describe(&other);
    if cfg!(windows) {
        stand.press(|| {});
        failed("another", &stand, false, "update.installed");
        return;
    }
    let refused = stand.prepare().err().and_then(|why| why.code());
    assert_eq!(refused, Some("update.package"));
    assert_eq!(std::fs::read_dir(stand.exchange()).unwrap().count(), 1);
    stand.describe(&signed);
    stand.press(|| {
        #[cfg(unix)]
        {
            use std::io::Write as _;
            let staged = program(&stand.staged());
            let mut staged = File::options().append(true).open(staged).unwrap();
            staged.write_all(b"more").unwrap();
        }
    });
    failed("changed", &stand, false, "update.package");
}

/// The program does not end: it is on the screen, so nothing is started; its next start opens the
/// files and tells why.
#[test]
fn the_program_stays_open() {
    let stand = Stand::new("mark", json!({ "end": 300 }));
    let running = Running::begin(&stand.state());
    assert!(running.alone());
    let pressed = stand.prepare().unwrap();
    std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
    let pipe = pressed.go().unwrap();
    stand.wait("the reason", || stand.state().join(FAILED).exists());
    drop((running, pipe));
    stand.settle();
    assert_eq!(stand.starts(), []);
    stand.start();
    failed("open", &stand, false, "update.still-open");
}

#[test]
fn the_program_gives_up() {
    let stand = Stand::new("mark", json!({}));
    drop(stand.prepare().unwrap());
    stand.settle();
    std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
    stand.start();
    check("given up", &stand, OLD, &[(OLD, true, None)]);
}

/// macOS ends a program signed by a Developer ID at its start when its file stands without its
/// bundle. An ad hoc one starts, but `codesign` refuses its file alone all the same.
#[cfg(target_os = "macos")]
#[test]
fn the_helper_runs_from_a_whole_bundle() {
    let stand = Stand::new("mark", json!({}));
    let pressed = stand.prepare().unwrap();
    let helper = pressed.helper().unwrap().to_string();
    let mut runs = Command::new("ps");
    let runs = runs.args(["-ww", "-o", "comm=", "-p", &helper]).output();
    let file = String::from_utf8(runs.unwrap().stdout).unwrap();
    let file = Path::new(file.trim_end());
    assert!(file.starts_with(stand.exchange()), "{file:?}");
    let mut verify = Command::new("codesign");
    tool(verify.args(["--verify", "--strict"]).arg(file));
    drop(pressed);
    let left = std::fs::read_dir(stand.exchange()).unwrap();
    let left: Vec<_> = left.map(|item| item.unwrap().file_name()).collect();
    assert_eq!(left, ["helper.lock"]);
}

/// The program lies on a volume of its own, which is full: the exchange folder's has room.
#[cfg(target_os = "macos")]
#[test]
fn the_disk_beside_the_program_is_full() {
    use std::io::Write as _;
    let stand = Stand::new("mark", json!({}));
    let (app, image) = (stand.root.join("app"), stand.root.join("small.dmg"));
    let aside = stand.root.join("aside");
    std::fs::rename(stand.place(), &aside).unwrap();
    let mut create = Command::new("hdiutil");
    tool(
        create
            .args(["create", "-size", "40m", "-fs", "HFS+"])
            .arg(&image),
    );
    let mut attach = Command::new("hdiutil");
    attach.args(["attach", "-nobrowse", "-mountpoint"]);
    tool(attach.arg(&app).arg(&image));
    copy(&aside, &stand.place());
    let mut filler = File::create(app.join("filler")).unwrap();
    while filler.write_all(&[1; 1 << 16]).is_ok() {}
    let length = filler.metadata().unwrap().len();
    filler.set_len(length - (1 << 20)).unwrap();
    drop(filler);
    let refused = stand.prepare().err();
    let mut detach = Command::new("hdiutil");
    tool(detach.args(["detach", "-force"]).arg(&app));
    assert!(matches!(refused, Some(Error::Space(_))), "{refused:?}");
}

/// A press that was canceled holds the folder while it clears it: the next one waits longer than
/// for a helper, until it is stopped.
#[test]
fn the_folder_is_still_being_cleared() {
    let stand = Stand::new("mark", json!({}));
    std::fs::create_dir_all(stand.exchange()).unwrap();
    let lock = File::create(stand.exchange().join("helper.lock")).unwrap();
    lock.lock().unwrap();
    let stop = Stop::new();
    std::thread::scope(|scope| {
        let stopped = scope.spawn(|| stand.prepare_until(&stop).err());
        std::thread::sleep(Duration::from_secs(3));
        assert!(!stopped.is_finished());
        let asked = Instant::now();
        stop.stop();
        assert!(matches!(stopped.join().unwrap(), Some(Error::Stopped)));
        assert!(asked.elapsed() < Duration::from_secs(20), "it waited on");
        let next = scope.spawn(|| stand.prepare().map(drop));
        std::thread::sleep(Duration::from_secs(3));
        drop(lock);
        next.join().unwrap().unwrap();
    });
}

/// A copy started after the word, while the program still holds the lock: it is seen, and leaves
/// the files to the start they are for.
#[test]
fn another_copy_starts() {
    let stand = Stand::new("mark", json!({}));
    let running = Running::begin(&stand.state());
    assert!(running.alone());
    let pressed = stand.prepare().unwrap();
    std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
    let pipe = pressed.go().unwrap();
    let mut copy = Command::new(program(&stand.place()));
    let mut copy = copy.arg("hold").spawn().unwrap();
    stand.wait("the copy", || stand.root.join("held").exists());
    drop((running, pipe));
    stand.wait("the reason", || stand.state().join(FAILED).exists());
    std::fs::write(stand.root.join("release"), b"").unwrap();
    copy.wait().unwrap();
    stand.settle();
    failed("a copy", &stand, false, "update.still-open");
}

/// The folder refuses the exchange, and with it the deletion of what was staged, which the next
/// start makes up for.
#[cfg(unix)]
#[test]
fn the_folder_refuses() {
    use std::os::unix::fs::PermissionsExt as _;
    let stand = Stand::new("mark", json!({}));
    let mode = |mode: u32| {
        let folder = stand.root.join("app");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    stand.press(|| mode(0o555));
    mode(0o755);
    failed("refused", &stand, false, "update.exchange");
}

/// Windows: the setup's exit code proves nothing; the program that stands does.
#[cfg(windows)]
#[test]
fn the_setup_does_not_install() {
    std::thread::scope(|scope| {
        for setup in ["nothing", "zero", "half", "hang"] {
            scope.spawn(move || {
                let stand = Stand::new("mark", json!({ "setup": setup }));
                stand.press(|| {});
                let version = std::fs::read_to_string(stand.root.join("key"));
                assert_eq!(version.unwrap(), OLD, "{setup}");
                failed(setup, &stand, false, "update.installed");
            });
        }
    });
}

/// Windows: a second copy of the new version runs while the old one goes back. Its file goes
/// aside, and stays with the plan until a start finds it free.
#[cfg(windows)]
#[test]
fn a_second_copy_of_the_new_version_runs() {
    let stand = Stand::new("twice", json!({}));
    let running = Running::begin(&stand.state());
    assert!(running.alone());
    let pressed = stand.prepare().unwrap();
    std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
    let pipe = pressed.go().unwrap();
    drop((running, pipe));
    stand.wait("the old version back", || stand.starts().len() == 2);
    let aside = stand.root.join("app").join(format!("{NAME}.old"));
    assert!(aside.exists());
    assert!(stand.exchange().join("plan.json").exists());
    std::fs::write(stand.root.join("release"), b"").unwrap();
    stand.settle();
    failed("twice", &stand, true, "update.start");
}

/// Ends the process `id`, as a sign-out would.
fn kill(id: u32) {
    let id = id.to_string();
    let mut command = match cfg!(windows) {
        true => Command::new("taskkill"),
        false => Command::new("kill"),
    };
    command.args(if cfg!(windows) {
        ["/F", "/PID"]
    } else {
        ["-9", "--"]
    });
    let said = command.arg(id).output().unwrap();
    assert!(said.status.success(), "{said:?}");
}

/// the program dies while it stages the new version, on macOS with the image attached.
#[test]
fn killed_while_staging() {
    let stand = Stand::new("mark", json!({}));
    std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
    let mut press = Command::new(program(&stand.place()));
    let mut press = press
        .arg("press")
        .arg(stand.root.join("signed"))
        .spawn()
        .unwrap();
    let begun = |folder: PathBuf, name: &str| {
        let items = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut items = items.map(|item| item.path());
        items.any(|path| {
            let is = path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(name);
            is && (path.is_file() || std::fs::read_dir(&path).is_ok_and(|all| all.count() > 0))
        })
    };
    stand.wait("the staging", || match SYSTEM {
        System::MacosUniversal => begun(stand.exchange(), "mount-"),
        // By the whole name: `plan.json.<id>.tmp` is a plan not yet written.
        System::WindowsX64 => stand.exchange().join("plan.json").is_file(),
        _ => begun(stand.root.join("app"), "."),
    });
    kill(press.id());
    press.wait().unwrap();
    // A tool of the system that had begun ends by itself.
    std::thread::sleep(Duration::from_millis(700));
    stand.settle();
    stand.start();
    check(
        "staging",
        &stand,
        OLD,
        &[(OLD, true, Some("update.interrupted"))],
    );
}

/// the helper dies before the exchange, between the exchange and the start, while the new
/// version is on its way, and with the new version, which then never showed the files.
#[test]
fn the_helper_is_killed() {
    let press = |stand: &Stand, before: bool| {
        let running = Running::begin(&stand.state());
        assert!(running.alone());
        let pressed = stand.prepare().unwrap();
        let helper = pressed.helper().unwrap();
        std::fs::write(stand.state().join(REOPEN), LIST).unwrap();
        let pipe = pressed.go().unwrap();
        if before {
            kill(helper);
        }
        drop((running, pipe));
        helper
    };
    let stand = Stand::new("mark", json!({}));
    press(&stand, true);
    stand.settle();
    stand.start();
    check(
        "before",
        &stand,
        OLD,
        &[(OLD, true, Some("update.interrupted"))],
    );

    let stand = Stand::new("mark", json!({ "dies": true }));
    press(&stand, false);
    stand.settle();
    assert_eq!(stand.starts(), []);
    stand.start();
    check("exchanged", &stand, NEW_RUNS, &[(NEW_RUNS, true, None)]);

    for (does, starts) in [("late", 1), ("late-end", 2)] {
        let stand = Stand::new(does, json!({}));
        let helper = press(&stand, false);
        stand.wait("the new version", || !stand.starts().is_empty());
        kill(helper);
        std::fs::write(stand.root.join("release"), b"").unwrap();
        stand.settle();
        if starts == 2 {
            stand.start();
        }
        check(
            does,
            &stand,
            NEW_RUNS,
            &vec![(NEW_RUNS, true, None); starts],
        );
    }
}

/// what is no plain file or folder under the one folder of the archive is refused, and
/// nothing is written outside.
#[cfg(unix)]
#[test]
fn unpacking() {
    use ifpdf_view_updates::replace::archive;
    use tar::EntryType;

    let folder = Folder::new();
    let pack = |entries: &[(&str, EntryType)]| {
        let package = folder.0.join("package");
        let zip = flate2::write::GzEncoder::new(
            File::create(&package).unwrap(),
            flate2::Compression::fast(),
        );
        let mut archive = tar::Builder::new(zip);
        for (name, kind) in entries {
            // The names stand in the header as they are: the builder refuses the bad ones.
            let mut header = tar::Header::new_gnu();
            let bytes = &mut header.as_old_mut().name;
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(*kind);
            header.set_mode(0o4755);
            if matches!(kind, EntryType::Symlink | EntryType::Link) {
                header.set_link_name("/etc/hosts").unwrap();
            }
            header.set_size(if kind.is_file() { 4 } else { 0 });
            header.set_cksum();
            let bytes: &[u8] = if kind.is_file() { b"file" } else { b"" };
            archive.append(&header, bytes).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap();
        package
    };
    let (file, dir) = (EntryType::Regular, EntryType::Directory);
    let to = folder.0.join("in/to");
    let unpack = |entries: &[(&str, EntryType)]| {
        let _ = std::fs::remove_dir_all(folder.0.join("in"));
        std::fs::create_dir_all(folder.0.join("in")).unwrap();
        archive::unpack(&pack(entries), &to, &Stop::new())
    };
    unpack(&[("a/", dir), ("a/b", file), ("a/c/d", file)]).unwrap();
    assert_eq!(std::fs::read(to.join("c/d")).unwrap(), b"file");
    for bad in [
        ("a/../../out", file),
        ("/a/out", file),
        ("../out", file),
        ("a/link", EntryType::Symlink),
        ("a/link", EntryType::Link),
        ("a/device", EntryType::Char),
        ("a/pipe", EntryType::Fifo),
        ("b/out", file),
        ("out", file),
    ] {
        let refused = unpack(&[("a/", dir), ("a/b", file), bad]).unwrap_err();
        assert_eq!(refused.code(), Some("update.package"), "{bad:?}");
        let inside = std::fs::read_dir(folder.0.join("in")).unwrap();
        assert_eq!(inside.count(), 1, "{bad:?}");
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1, "{bad:?}");
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 2, "{bad:?}");
    }
}

/// What a system says of a place, as the test has it.
struct Told {
    remote: bool,
    developer: bool,
    keys: usize,
}

impl replace::Os for Told {
    fn start(&self, _: &Path, _: &Path) -> std::io::Result<Box<dyn replace::Started>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    fn is_remote(&self, place: &Path) -> bool {
        self.remote || replace::Direct.is_remote(place)
    }

    /// No test signs with a Developer ID: the real answer is always no.
    fn has_developer_id(&self, place: &Path) -> bool {
        self.developer || replace::Direct.has_developer_id(place)
    }

    fn uninstall(&self, folder: &Path) -> Vec<replace::Uninstall> {
        assert!(folder.ends_with("app"));
        let key = |at: usize| replace::Uninstall {
            key: format!("key {at}"),
            version: OLD.to_string(),
        };
        (0..self.keys).map(key).collect()
    }
}

/// the way of a copy, and each reason of the way by hand.
#[test]
fn the_ways() {
    use replace::{Reason, Way};

    let stand = Stand::new("mark", json!({}));
    let app = stand.root.join("app");
    let of = |file: &Path, told: &Told| {
        let own = Own {
            asked: ASKED,
            keys: &[public(KEY)],
            file,
            state: &stand.state(),
            cache: &stand.root.join("cache"),
        };
        let way = replace::way(&own, &description("0.2.0", 101, b""), told);
        assert_eq!(
            std::fs::read_dir(&app).unwrap().count(),
            1,
            "the trial file is gone"
        );
        way
    };
    let file = program(&stand.place());
    let told = Told {
        remote: false,
        developer: false,
        keys: 1,
    };
    let hand = |reason: Reason| Way::ByHand(Some(reason));
    let key = |at: usize| replace::Uninstall {
        key: format!("key {at}"),
        version: OLD.to_string(),
    };
    #[cfg(target_os = "linux")]
    {
        // Without a marker nothing says what is the archive's.
        assert_eq!(of(&file, &told), hand(Reason::Others));
        let marker = json!({
            "format": 1, "product": "trial", "system": SYSTEM.name(),
            "files": [NAME, "package.json", "share/icon"],
        });
        std::fs::create_dir(stand.place().join("share")).unwrap();
        std::fs::write(stand.place().join("share/icon"), b"").unwrap();
        std::fs::write(stand.place().join("package.json"), marker.to_string()).unwrap();
    }
    let itself = of(&file, &told);
    assert_eq!(itself, Way::Itself(cfg!(windows).then(|| key(0))));
    #[cfg(target_os = "linux")]
    {
        let own = stand.place().join("share/mine.pdf");
        std::fs::write(&own, b"").unwrap();
        assert_eq!(of(&file, &told), hand(Reason::Others));
        std::fs::remove_file(own).unwrap();
        assert_eq!(of(&file, &told), itself);
    }

    assert_eq!(
        of(
            &file,
            &Told {
                remote: true,
                ..told
            }
        ),
        hand(Reason::Network)
    );
    if cfg!(windows) {
        for keys in [0, 2] {
            assert_eq!(of(&file, &Told { keys, ..told }), hand(Reason::Installer));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |mode: u32| {
            std::fs::set_permissions(&app, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        // The program's own folder may be written, the one above it not.
        mode(0o555);
        let refused = of(&file, &told);
        mode(0o755);
        assert_eq!(refused, hand(Reason::Folder));
    }
    #[cfg(target_os = "macos")]
    {
        let label = "0081;00000000;Test;";
        let mut labels = Command::new("xattr");
        labels.args(["-w", "com.apple.quarantine", label]);
        tool(labels.arg(stand.place()));
        assert_eq!(of(&file, &told), hand(Reason::Download));
        let signed = Told {
            developer: true,
            ..told
        };
        assert_eq!(of(&file, &signed), itself);

        let mount = stand.root.join("mount");
        std::fs::create_dir(&mount).unwrap();
        let mut attach = Command::new("hdiutil");
        attach.args(["attach", "-nobrowse", "-readonly", "-mountpoint"]);
        tool(attach.arg(&mount).arg(Made::get().of("package")));
        let refused = of(&program(&mount.join(PLACE)), &told);
        tool(
            Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&mount),
        );
        assert_eq!(refused, hand(Reason::Image));

        // where macOS runs a copy that was not moved from where it was unpacked.
        let aside = stand.root.join("AppTranslocation/d").join(PLACE);
        assert_eq!(of(&program(&aside), &told), hand(Reason::Moved));
    }

    // a Flatpak, its files laid out as `/app`: its portal needs both the address in them and
    // the commit in the signed text.
    let files = stand.root.join("flatpak");
    let flatpak = |ostree: Option<String>| {
        let of = Description {
            ostree,
            ..description("0.2.0", 101, b"")
        };
        let own = Own {
            asked: ifpdf_view_updates::Asked {
                system: System::LinuxX64Flatpak,
                ..ASKED
            },
            keys: &[public(KEY)],
            file: &files.join("bin/program"),
            state: &stand.state(),
            cache: &stand.root.join("cache"),
        };
        replace::way(&own, &of, &told)
    };
    let commit = || Some("5".repeat(64));
    assert_eq!(flatpak(commit()), Way::ByHand(None));
    std::fs::create_dir_all(files.join("share/updates")).unwrap();
    std::fs::write(files.join(replace::way::REPOSITORY), "https://host/x\n").unwrap();
    assert_eq!(flatpak(commit()), Way::Portal);
    assert_eq!(flatpak(None), Way::ByHand(None));
}

/// when a start keeps its files to itself. A `WANTED` mark not counted, a good
/// update's new version would hand its window over and end, and be rolled back.
#[test]
fn an_update_under_way() {
    let mark = |number: u32, version: &str| json!({ "format": 1, "try": "ab".repeat(16), "version": version, "number": number });
    let (this, other) = (mark(2, NEW), mark(3, "0.3.0"));
    let failed = |shown: bool| {
        let mut failed = this.clone();
        failed["code"] = json!("update.interrupted");
        failed["shown"] = json!(shown);
        failed
    };
    // The files in the state folder; whether an update is under way for the build 0.2.0 (2), and
    // whether its failure is untold to the build 0.1.0 (1).
    type Row<'a> = (&'a str, &'a [(&'a str, String)], bool, bool);
    let table: [Row; 9] = [
        ("nothing", &[], false, false),
        ("an empty list", &[(REOPEN, String::new())], false, false),
        ("a list", &[(REOPEN, LIST.to_string())], true, false),
        ("wanted", &[(WANTED, this.to_string())], true, false),
        (
            "answered",
            &[(WANTED, this.to_string()), (STARTED, this.to_string())],
            false,
            false,
        ),
        (
            "another's answer",
            &[(WANTED, this.to_string()), (STARTED, other.to_string())],
            true,
            false,
        ),
        (
            "another build",
            &[(WANTED, other.to_string())],
            false,
            false,
        ),
        (
            "failed",
            &[(FAILED, failed(false).to_string())],
            false,
            true,
        ),
        ("told", &[(FAILED, failed(true).to_string())], false, false),
    ];
    let build = |number, version| ifpdf_view_updates::Build::new(version, number).unwrap();
    let new = build(2, NEW_RUNS);
    for (name, files, under_way, untold) in table {
        let folder = Folder::new();
        for (file, text) in files {
            std::fs::write(folder.0.join(file), text).unwrap();
        }
        assert_eq!(
            replace::under_way(&folder.0, Some(&new)),
            under_way,
            "{name}"
        );
        assert_eq!(
            replace::failure_untold(&folder.0, &build(1, OLD)),
            untold,
            "{name}"
        );
    }
}
