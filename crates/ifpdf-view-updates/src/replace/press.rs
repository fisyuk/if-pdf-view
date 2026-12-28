//! The press, in the program that is still open: whatever can fail here fails here, and the
//! program goes on.

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::helper::{GO, READY};
use super::{
    ARGUMENT, Beside, Left, Limits, Log, Mark, Own, PAUSE, PLAN, Plan, Started as _, Uninstall,
    apart, clear, copy, hold, place, program_in, write,
};
use crate::signed::Signed;
use crate::{Error, Stop, System, fetch};

/// How long a helper that was given up, or the folder's lock, is waited for.
pub(super) const LEAVES: Duration = Duration::from_secs(2);
/// How long a press waits for that lock: one that was canceled holds it through both tries of
/// [`super::exchange::detach`].
const CANCELED: Duration = super::exchange::DETACH
    .saturating_mul(2)
    .saturating_add(LEAVES);

/// A press that is prepared: the new version is staged and checked, and the helper waits for its
/// word. Dropped without [`Pressed::go`] it takes all of it back.
#[derive(Debug)]
pub struct Pressed {
    folder: PathBuf,
    system: System,
    left: Left,
    helper: Option<(Child, ChildStdin)>,
    /// The helper has its word: the rest is its own.
    gone: bool,
}

/// Prepares the exchange of the running program `own` for the build of `of`, whose checked package
/// lies in the updates folder. `uninstall`: on Windows, the key that names the program's folder.
pub fn prepare(
    own: &Own<'_>,
    of: &Signed,
    uninstall: Option<Uninstall>,
    limits: &Limits,
    stop: &Stop,
) -> Result<Pressed, Error> {
    let disk = |error: io::Error| fetch::disk(of)(error);
    let system = own.asked.system;
    let place = place(system, own.file)
        .ok_or_else(|| Error::Folder("the program's place is not known".to_string()))?;
    let folder = own.folder();
    fetch::make(&folder).map_err(disk)?;
    let lock = hold_soon(&folder, CANCELED, stop).map_err(|error| match error.kind() {
        _ if stop.is_stopped() => Error::Stopped,
        // The helper of another press is at work.
        io::ErrorKind::WouldBlock => Error::StillOpen,
        _ => disk(error),
    })?;
    clear(&folder, system, Left::read(&folder).as_ref());

    let left = Left {
        mark: Mark::new(of.build()),
        place,
    };
    let text = String::from_utf8(of.text().to_vec())
        .map_err(|error| Error::Answer(format!("the signed text: {error}")))?;
    let plan = Plan {
        left: left.clone(),
        text,
        uninstall,
    };
    let mut pressed = Pressed {
        folder,
        system,
        left,
        helper: None,
        gone: false,
    };
    let staged = write(&pressed.folder, PLAN, &plan)
        .map_err(disk)
        .and_then(|()| pressed.stage(own, of, limits, stop));
    let helper = staged.and_then(|helper| {
        // The helper takes it.
        drop(lock);
        pressed.start(&helper, limits, stop)
    });
    helper.map(|()| pressed).map_err(|error| match error {
        Error::Space(_) => Error::Space(of.file.size),
        error => error,
    })
}

impl Pressed {
    /// The helper's process number.
    pub fn helper(&self) -> Option<u32> {
        self.helper.as_ref().map(|(helper, _)| helper.id())
    }

    /// The helper, whose file is given back, and on macOS and for the archive the new version beside
    /// the old one, which starts here and is the signed one.
    fn stage(
        &self,
        own: &Own<'_>,
        of: &Signed,
        limits: &Limits,
        stop: &Stop,
    ) -> Result<PathBuf, Error> {
        let disk = |error: io::Error| fetch::disk(of)(error);
        let name = own.file.file_name().unwrap_or_default();
        let bundle = (self.system == System::MacosUniversal)
            .then(|| (self.folder).join(self.left.place.file_name().unwrap_or(name)));
        let helper = match &bundle {
            Some(bundle) => program_in(self.system, bundle, name),
            None => {
                let helper = self.folder.join(name);
                copy(own.file, &helper).map_err(disk)?;
                helper
            }
        };
        #[cfg(unix)]
        {
            use super::exchange::stage::Stage;
            use super::{quiet, run};

            let log = Log::open(&self.folder);
            let package = fetch::package(&own.cache.join(fetch::FOLDER), &of.file);
            let beside = Beside::of(self.system, &self.left.place, &self.left.mark.attempt);
            let stage = Stage {
                folder: &self.folder,
                mark: &self.left.mark,
                beside: &beside,
                limits,
                log: &log,
                stop,
            };
            // A tool of the system says no more than that it failed, and `ditto` deletes the file
            // it had no room for: the disk `to` lies on is full while two programs do not fit.
            let failed = |error: Error, to: &Path| {
                let least = of.program.size.saturating_mul(2);
                let full = rustix::fs::statvfs(to)
                    .is_ok_and(|disk| disk.f_bavail.saturating_mul(disk.f_frsize) < least);
                match error {
                    Error::Exchange(_) if full => Error::Space(of.file.size),
                    error => error,
                }
            };
            if let Some(to) = bundle {
                let copied = stage.ditto(&self.left.place, &to);
                copied.map_err(|error| failed(error, &self.folder))?;
            }
            // The new version is written beside the program, which may be another volume.
            let beside_it = self.left.place.parent().unwrap_or(&self.left.place);
            let staged = stage.stage(self.system, &package);
            staged.map_err(|error| failed(error, beside_it))?;
            let program = program_in(self.system, &beside.staged, name);
            is_signed(&program, of, stop)?;
            let mut ask = Command::new(&program);
            let said = run(quiet(&mut ask).arg("--version"), limits.version, stop);
            match said {
                Ok(Some(status)) if status.success() => {}
                _ if stop.is_stopped() => return Err(Error::Stopped),
                other => return Err(Error::Package(format!("--version: {other:?}"))),
            }
        }
        #[cfg(not(unix))]
        let _ = (limits, stop, Beside::of, Log::open);
        Ok(helper)
    }

    /// Starts the helper and waits for its word that it stands ready.
    fn start(&mut self, helper: &Path, limits: &Limits, stop: &Stop) -> Result<(), Error> {
        let mut command = Command::new(helper);
        command
            .arg(ARGUMENT)
            .arg(self.folder.join(PLAN))
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let refused = |error: io::Error| Error::Exchange(error.to_string());
        let mut child = apart(&mut command).spawn().map_err(refused)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            child.end();
            return Err(Error::Interrupted);
        };
        self.helper = Some((child, input));
        let (says, said) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(output).read_line(&mut line);
            let _ = says.send(line);
        });
        let until = Instant::now() + limits.ready;
        loop {
            match said.recv_timeout(PAUSE) {
                Ok(line) if line.trim_end() == READY => return Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < until => {}
                other => {
                    let ended = self.helper_ended(other.is_ok());
                    tracing::warn!(?other, ended, "the helper does not stand ready");
                    return Err(Error::Interrupted);
                }
            }
            if stop.is_stopped() {
                return Err(Error::Stopped);
            }
        }
    }

    /// How the helper ended, its status or its signal, if it has; `closed`: its output has, a moment
    /// before its end can be asked for.
    fn helper_ended(&mut self, closed: bool) -> Option<String> {
        let (helper, _) = self.helper.as_mut()?;
        let until = Instant::now() + LEAVES;
        loop {
            match helper.try_wait() {
                Ok(None) if closed && Instant::now() < until => std::thread::sleep(PAUSE),
                ended => return ended.ok()?.map(|status| status.to_string()),
            }
        }
    }

    /// Gives the helper its word: once this program has ended the exchange is made. The end of
    /// the program is the end of the pipe given back: it is kept to the end of the process.
    pub fn go(mut self) -> Result<ChildStdin, Error> {
        let Some((child, mut input)) = self.helper.take() else {
            return Err(Error::Interrupted);
        };
        match input.write_all(GO).and_then(|()| input.flush()) {
            Ok(()) => {
                self.gone = true;
                Ok(input)
            }
            Err(error) => {
                tracing::warn!(%error, "the helper has gone");
                self.helper = Some((child, input));
                Err(Error::Interrupted)
            }
        }
    }
}

impl Drop for Pressed {
    fn drop(&mut self) {
        if self.gone {
            return;
        }
        if let Some((mut helper, input)) = self.helper.take() {
            drop(input);
            let until = Instant::now() + LEAVES;
            while !helper.ended() && Instant::now() < until {
                std::thread::sleep(PAUSE);
            }
            helper.end();
        }
        match hold_soon(&self.folder, LEAVES, &Stop::new()) {
            Ok(_lock) => {
                clear(&self.folder, self.system, Some(&self.left));
            }
            Err(error) => tracing::warn!(%error, "the staged update is left for the next start"),
        }
    }
}

/// The folder's lock, waited for up to `limit` or to the stop: a process this one is starting on
/// another thread holds a copy of every open file until its own program begins.
pub(super) fn hold_soon(folder: &Path, limit: Duration, stop: &Stop) -> io::Result<File> {
    let until = Instant::now() + limit;
    let waits = || Instant::now() < until && !stop.is_stopped();
    loop {
        match hold(folder) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && waits() => {
                std::thread::sleep(PAUSE);
            }
            held => return held,
        }
    }
}

/// Whether the file at `program` is the one the signed text names.
pub(super) fn is_signed(program: &Path, of: &Signed, stop: &Stop) -> Result<(), Error> {
    match fetch::hold_as(program, of.program.size, &of.program.sha256, stop) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(Error::Package("another program".to_string())),
        Err(_) if stop.is_stopped() => Err(Error::Stopped),
        Err(error) => Err(Error::Package(error.to_string())),
    }
}
