//! The helper: a copy of the running program's file, on macOS of its bundle, that waits for its
//! end, exchanges it, starts the new version, and brings the old one back when that gives no mark.
//! It has no window; its lines
//! go to its log, which the next start repeats.

use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::press::LEAVES;
use super::{
    Beside, FAILED, Failed, Limits, Log, Mark, OldVersion, Os, Own, PAUSE, PLAN, Plan, REOPEN,
    Started, Uninstall, delete, program_in, read, write, write_bytes,
};
use crate::running::Running;
use crate::signed::{self, Signed};
use crate::{Error, Stop, System, fetch, order};

/// The word of the program that is about to end.
pub(super) const GO: &[u8] = b"go\n";
/// How long the system's answer to the last start is waited for.
const ANSWER: Duration = Duration::from_secs(10);
/// The helper's one line.
pub(super) const READY: &str = "ready";

/// What the program that waits to be replaced says.
enum Heard {
    Go,
    End,
}

/// One installation at work.
struct Work<'a> {
    own: &'a Own<'a>,
    os: &'a dyn Os,
    limits: &'a Limits,
    folder: &'a Path,
    log: Log,
    mark: Mark,
    of: Signed,
    /// Windows: the key whose version goes back with the old program.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "only a setup writes the key")
    )]
    uninstall: Option<Uninstall>,
    place: PathBuf,
    program: PathBuf,
    beside: Beside,
    /// The program did not end: it is on the screen.
    open: bool,
    running: Option<Running>,
    exchanged: bool,
    started: Option<Box<dyn Started>>,
}

/// Does what the plan at `plan` says for the program `own`, whose helper this process is; `input`
/// is the pipe the running program holds, `output` the one it reads. The error is why the new
/// version does not stand; the old one is back and started by then. An input that ends without a
/// word is a program that gave up or died: nothing is touched.
pub fn finish(
    plan: &Path,
    own: &Own<'_>,
    os: &dyn Os,
    limits: &Limits,
    input: impl Read + Send + 'static,
    mut output: impl Write,
) -> Result<(), Error> {
    let folder = plan.parent().unwrap_or(plan);
    let disk = |error: io::Error| Error::Folder(error.to_string());
    // To the end of the process: whoever clears the folder sees a helper at work.
    let _lock = super::press::hold_soon(folder, LEAVES, &Stop::new()).map_err(disk)?;
    let plan: Plan =
        read(plan).ok_or_else(|| Error::Folder("the plan does not read".to_string()))?;
    let of = signed::read(plan.text.as_bytes(), own.keys, &own.asked)?;
    let newer = own.build().is_some_and(|ours| {
        matches!(
            order::standing(&ours, None, of.build()),
            Ok(order::Standing::Newer)
        )
    });
    let mark = plan.left.mark.clone();
    let place = plan.left.place.clone();
    let name = own.file.file_name().unwrap_or_default().to_os_string();
    let program = program_in(own.asked.system, &place, &name);
    if !newer
        || !mark.is_whole()
        || mark.build().as_ref() != Some(of.build())
        || super::place(own.asked.system, &program).as_ref() != Some(&place)
    {
        return Err(Error::Answer("the plan is of another build".to_string()));
    }
    let mut work = Work {
        beside: Beside::of(own.asked.system, &place, &mark.attempt),
        log: Log::open(folder),
        own,
        os,
        limits,
        folder,
        mark,
        of,
        uninstall: plan.uninstall,
        place,
        program,
        open: false,
        running: None,
        exchanged: false,
        started: None,
    };
    let heard = listen(input);
    writeln!(output, "{READY}")
        .and_then(|()| output.flush())
        .map_err(disk)?;
    drop(output);
    if !matches!(heard.recv(), Ok(Heard::Go)) {
        return Ok(());
    }
    match work.forward(&heard) {
        Ok(()) => {
            work.log.line("the new version stands");
            work.done();
            Ok(())
        }
        Err(why) => {
            work.log.line(&format!("not installed: {why}"));
            work.back(&why);
            Err(why)
        }
    }
}

/// Hears the input to its end, on a thread of its own.
fn listen(input: impl Read + Send + 'static) -> Receiver<Heard> {
    let (says, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        let mut line = Vec::new();
        while matches!(input.read_until(b'\n', &mut line), Ok(length) if length > 0) {
            if line == GO {
                let _ = says.send(Heard::Go);
            }
            line.clear();
        }
        let _ = says.send(Heard::End);
    });
    heard
}

impl Work<'_> {
    fn forward(&mut self, heard: &Receiver<Heard>) -> Result<(), Error> {
        let until = Instant::now() + self.limits.end;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match heard.recv_timeout(left) {
                Ok(Heard::Go) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.open = true;
                    return Err(Error::StillOpen);
                }
                Ok(Heard::End) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.log.line("the program has ended");

        let running = Running::begin(self.own.state);
        let until = Instant::now() + self.limits.alone;
        while !running.alone() {
            if Instant::now() >= until {
                return Err(Error::StillOpen);
            }
            std::thread::sleep(PAUSE);
        }
        self.running = Some(running);

        self.exchange()?;
        self.log.line("exchanged");

        // From here on the new version may take the files to open again.
        let disk = |error: io::Error| fetch::disk(&self.of)(error);
        match std::fs::read(self.own.state.join(REOPEN)) {
            Ok(list) => write_bytes(self.folder, REOPEN, &list).map_err(disk)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(disk(error)),
        }
        self.mark.wait(self.own.state).map_err(disk)?;
        self.running = None;
        let started = self.os.start(&self.place, &self.program);
        self.started = Some(started.map_err(|error| match self.own.asked.system {
            System::WindowsX64 => Error::Refused(error.to_string()),
            _ => Error::Start(error.to_string()),
        })?);
        self.wait_for_the_mark()
    }

    /// The new version answers, or ends, or neither in its time.
    fn wait_for_the_mark(&mut self) -> Result<(), Error> {
        let until = Instant::now() + self.limits.mark;
        loop {
            // Asked before the mark is read: one written right before the end counts.
            let ended = self.started.as_mut().is_some_and(|started| started.ended());
            if self.mark.is_answered(self.own.state) {
                return Ok(());
            }
            if ended {
                let why = self.started.as_ref().and_then(|started| started.why());
                let why = why.unwrap_or_else(|| "it ended".to_string());
                return Err(Error::Start(why));
            }
            if Instant::now() >= until {
                return Err(Error::Start("it gave no mark".to_string()));
            }
            std::thread::sleep(PAUSE);
        }
    }

    #[cfg(unix)]
    fn exchange(&mut self) -> Result<(), Error> {
        let name = self.program.file_name().unwrap_or_default();
        let staged = program_in(self.own.asked.system, &self.beside.staged, name);
        super::press::is_signed(&staged, &self.of, &Stop::new())?;
        super::exchange::swap(&self.beside, &self.place)
            .map_err(|error| Error::Exchange(error.to_string()))?;
        self.exchanged = true;
        Ok(())
    }

    #[cfg(windows)]
    fn exchange(&mut self) -> Result<(), Error> {
        let package = self.package();
        let held = fetch::hold(&package, &self.of.file, &Stop::new())
            .map_err(|error| Error::Package(error.to_string()))?
            .ok_or_else(|| Error::Package("another package".to_string()))?;
        super::exchange::free(&self.program, self.limits.free).map_err(|_| Error::StillOpen)?;
        let setup = super::exchange::setup(&package, &self.program, self.limits.setup, &self.log);
        drop(held);
        setup.map_err(|error| Error::Exchange(error.to_string()))?;
        // The exit code proves nothing: a setup over a running program answers 0.
        self.exchanged = true;
        super::press::is_signed(&self.program, &self.of, &Stop::new()).map_err(|_| Error::Installed)
    }

    /// Puts the old version back; the error says where it lies when it cannot.
    #[cfg(unix)]
    fn put_back(&self) -> Result<(), PathBuf> {
        let old = super::exchange::waiting(&self.beside).unwrap_or(&self.beside.staged);
        super::exchange::swap(&self.beside, &self.place).map_err(|error| {
            self.log
                .line(&format!("the old version is not back: {error}"));
            old.clone()
        })
    }

    #[cfg(windows)]
    fn put_back(&self) -> Result<(), PathBuf> {
        let limit = self.limits.free;
        let back = super::exchange::put_back(self.own.file, &self.program, &self.beside, limit);
        if let Some(uninstall) = &self.uninstall
            && let Err(error) = self.os.set_version(&uninstall.key, &uninstall.version)
        {
            self.log
                .line(&format!("the version of the uninstall key: {error}"));
        }
        back.map_err(|error| {
            self.log
                .line(&format!("the old version is not back: {error}"));
            self.beside.staged.clone()
        })
    }

    fn package(&self) -> PathBuf {
        let updates = self.own.cache.join(fetch::FOLDER);
        fetch::package(&updates, &self.of.file)
    }

    /// The new version stands: the copy of the list goes first, for with the mark gone it would
    /// say that the files were never opened; the plan last.
    fn done(&self) {
        delete(&self.folder.join(REOPEN));
        let gone = self.beside.delete();
        if let Some(folder) = self.package().parent() {
            delete(folder);
        }
        Mark::forget(self.own.state);
        delete(&self.own.state.join(FAILED));
        if gone {
            delete(&self.folder.join(PLAN));
        }
    }

    /// The one way back of every failure.
    fn back(&mut self, why: &Error) {
        if let Some(mut started) = self.started.take() {
            started.end();
        }
        Mark::forget(self.own.state);
        let kept = match self.exchanged {
            true => self.put_back().err(),
            // Between two renames, the undoing refused too: the only old version lies aside.
            false => Some(self.beside.aside.clone())
                .filter(|old| !super::is_there(&self.place) && super::is_there(old)),
        };
        let copy = self.folder.join(REOPEN);
        if let Ok(list) = std::fs::read(&copy)
            && let Err(error) = write_bytes(self.own.state, REOPEN, &list)
        {
            self.log
                .line(&format!("the files to open again are lost: {error}"));
        }
        let mut failed = Failed::new(&self.mark, why);
        failed.kept = kept.clone().map(|path| OldVersion {
            version: self.own.asked.version.to_string(),
            path,
        });
        failed.package = Some(self.package()).filter(|package| package.is_file());
        if let Err(error) = write(self.own.state, FAILED, &failed) {
            self.log
                .line(&format!("the reason is not written: {error}"));
        }
        delete(&copy);
        // The old version that could not be put back is the person's from now on.
        if kept.is_some() || self.beside.delete() {
            delete(&self.folder.join(PLAN));
        }
        self.running = None;
        if self.open {
            return;
        }
        let refused = match self.os.start(&self.place, &self.program) {
            Ok(mut started) => answer(started.as_mut()),
            Err(error) => Some(error.to_string()),
        };
        if let Some(why) = refused {
            self.log.line(&format!("the last start: {why}"));
        }
    }
}

/// Waits for the system's answer to the last start, which may come to nothing when this process
/// ends before it; a refusal, or that there was no answer.
fn answer(started: &mut dyn Started) -> Option<String> {
    let until = Instant::now() + ANSWER;
    while !started.answered() {
        if Instant::now() >= until {
            return Some("the system gave no answer".to_string());
        }
        std::thread::sleep(PAUSE);
    }
    started.why()
}
