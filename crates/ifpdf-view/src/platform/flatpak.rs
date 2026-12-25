//! The Flatpak portal, which installs an update when the program asks.
//!
//! It is called on a job's thread. No test calls it: the runs show it.

use std::collections::HashMap;
use std::io::Read as _;
use std::sync::Arc;
use std::sync::mpsc;

use ifpdf_view_commands::updates::{Commits, Desktop, Portal, Refusal, answer};
use ifpdf_view_updates::Stop;
use ifpdf_view_updates::replace::way::has_repository;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, message::Type};

const PORTAL: &str = "org.freedesktop.portal.Flatpak";
const PLACE: &str = "/org/freedesktop/portal/Flatpak";
const MONITOR: &str = "org.freedesktop.portal.Flatpak.UpdateMonitor";
/// Written by Flatpak, not by the program.
pub(crate) const INFO: &str = "/.flatpak-info";
/// `Spawn`'s flag "latest version".
const LATEST: u32 = 2;
/// The first version of the portal that has `CreateUpdateMonitor`.
const LEAST: u32 = 2;

type Options<'a> = HashMap<&'a str, Value<'a>>;

/// The portal for the program `id` of a Flatpak that came with the address of a repository; none
/// for any other copy.
pub(crate) fn desktop(id: Option<&str>) -> Option<Desktop> {
    let running = commit(&std::fs::read_to_string(INFO).ok()?)?;
    let program = super::replace::program()?;
    has_repository(&program).then(|| Desktop {
        portal: Arc::new(Here { running, program }),
        id: id.unwrap_or_default().to_string(),
    })
}

/// The `app-commit` of the text of [`INFO`].
fn commit(info: &str) -> Option<String> {
    let mut lines = info.lines();
    let commit = lines.find_map(|line| line.strip_prefix("app-commit="))?;
    Some(commit.trim().to_string())
}

struct Here {
    running: String,
    program: std::path::PathBuf,
}

/// What an error of the bus means, by the same function as the portal's own.
fn refusal(error: zbus::Error) -> Refusal {
    let zbus::Error::MethodError(name, words, _) = &error else {
        return Refusal::Words(error.to_string());
    };
    let words = words.as_deref().unwrap_or_default();
    match answer(3, (name.as_str(), words), false) {
        Some(Err(refusal)) => refusal,
        _ => Refusal::Words(words.to_string()),
    }
}

/// A connection to a portal that knows of updates.
fn connect() -> Result<Connection, Refusal> {
    let connection = Connection::session().map_err(refusal)?;
    let version = connection.call_method(
        Some(PORTAL),
        PLACE,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(PORTAL, "version"),
    );
    let version = match version {
        Ok(reply) => reply.body().deserialize::<OwnedValue>().ok(),
        Err(zbus::Error::MethodError(name, words, _)) => {
            tracing::info!(name = name.as_str(), ?words, "no portal of Flatpak");
            None
        }
        Err(error) => return Err(refusal(error)),
    };
    let version = version.and_then(|version| u32::try_from(version).ok());
    match version.is_some_and(|version| version >= LEAST) {
        true => Ok(connection),
        false => Err(Refusal::Absent),
    }
}

/// Starts `command` in the version that is installed; its standard output goes to `output`.
fn spawn(connection: &Connection, command: &[&[u8]], output: Option<Fd<'_>>) -> zbus::Result<()> {
    let ended = |text: &[u8]| [text, b"\0"].concat();
    let command: Vec<Vec<u8>> = command.iter().map(|word| ended(word)).collect();
    let files: HashMap<u32, Fd<'_>> = output.into_iter().map(|output| (1, output)).collect();
    let variables: HashMap<&str, &str> = HashMap::new();
    let options = Options::new();
    let body = (ended(b"/"), command, files, variables, LATEST, options);
    connection
        .call_method(Some(PORTAL), PLACE, Some(PORTAL), "Spawn", &body)
        .map(drop)
}

/// What an iterator of the portal's signals tells the one who waits.
enum Told {
    Progress(HashMap<String, OwnedValue>),
    Stopped,
    Ended,
}

impl Portal for Here {
    fn installed(&self) -> Result<Commits, Refusal> {
        let connection = connect()?;
        let words = |error: std::io::Error| Refusal::Words(error.to_string());
        let (mut output, into) = std::io::pipe().map_err(words)?;
        let command: [&[u8]; 2] = [b"cat", INFO.as_bytes()];
        spawn(&connection, &command, Some(Fd::from(&into))).map_err(refusal)?;
        drop(into);
        let mut info = String::new();
        output.read_to_string(&mut info).map_err(words)?;
        let installed = commit(&info);
        let installed = installed.ok_or_else(|| Refusal::Words(format!("no commit: {info}")))?;
        tracing::info!(running = self.running, installed, "the commits");
        Ok(Commits {
            running: self.running.clone(),
            installed,
        })
    }

    fn update(&self, stop: &Stop, part: &mut dyn FnMut(f64)) -> Result<(), Refusal> {
        let connection = connect()?;
        let begin = || -> zbus::Result<(OwnedObjectPath, MessageIterator)> {
            let reply = connection.call_method(
                Some(PORTAL),
                PLACE,
                Some(PORTAL),
                "CreateUpdateMonitor",
                &(Options::new(),),
            )?;
            let monitor: OwnedObjectPath = reply.body().deserialize()?;
            // Before the call, for the first answers may come before the call returns.
            let signals = MatchRule::builder()
                .msg_type(Type::Signal)
                .interface(MONITOR)?
                .member("Progress")?
                .path(monitor.clone().into_inner())?
                .build();
            let signals = MessageIterator::for_match_rule(signals, &connection, None)?;
            Ok((monitor, signals))
        };
        let (monitor, signals) = begin().map_err(refusal)?;
        let call = |method: &str| -> zbus::Result<()> {
            let place = monitor.as_str();
            let to = Some(PORTAL);
            let reply = match method {
                "Update" => {
                    connection.call_method(to, place, Some(MONITOR), method, &("", Options::new()))
                }
                _ => connection.call_method(to, place, Some(MONITOR), method, &()),
            };
            reply.map(drop)
        };
        let (tell, told) = mpsc::channel();
        let stopped = tell.clone();
        stop.on_stop(move || drop(stopped.send(Told::Stopped)));
        // It ends with the connection.
        std::thread::spawn(move || {
            for signal in signals.flatten() {
                let info = signal
                    .body()
                    .deserialize::<(HashMap<String, OwnedValue>,)>();
                let Ok((info,)) = info else { continue };
                if tell.send(Told::Progress(info)).is_err() {
                    return;
                }
            }
            tell.send(Told::Ended).ok();
        });
        let wait = || loop {
            let info = match told.recv() {
                Ok(Told::Progress(info)) => info,
                Ok(Told::Stopped) => return Err(Refusal::Stopped),
                Ok(Told::Ended) | Err(_) => {
                    return Err(Refusal::Words("the bus closed the connection".to_string()));
                }
            };
            let number = |name: &str| u32::try_from(info.get(name)?.try_clone().ok()?).ok();
            let words = |name: &str| {
                let words = info.get(name).and_then(|words| words.try_clone().ok());
                words.and_then(|words| String::try_from(words).ok())
            };
            let counted = number("n_ops").filter(|count| *count > 0);
            if let Some(count) = counted {
                let done = number("op").unwrap_or(0);
                let of_this = number("progress").unwrap_or(0);
                let done = f64::from(done) + f64::from(of_this) / 100.0;
                part((done / f64::from(count)).min(1.0));
            }
            let status = number("status").unwrap_or(0);
            let error = (words("error"), words("error_message"));
            if status != 0 {
                tracing::info!(status, ?error, ?counted, "the portal's answer");
            }
            let (name, more) = (error.0.unwrap_or_default(), error.1.unwrap_or_default());
            if let Some(ended) = answer(status, (&name, &more), info.contains_key("n_ops")) {
                return ended;
            }
        };
        let mut wait = wait;
        // Canceled before the call: the system's question would stay on the screen.
        let ended = match stop.is_stopped() {
            true => Err(Refusal::Stopped),
            false => match call("Update") {
                Ok(()) => wait(),
                Err(error) => Err(refusal(error)),
            },
        };
        // In the middle of the work this stops it, and the old version stays whole.
        if let Err(error) = call("Close") {
            tracing::info!(%error, "the monitor is not closed");
        }
        connection.close().ok();
        ended
    }

    fn start(&self) -> Result<(), Refusal> {
        use std::os::unix::ffi::OsStrExt as _;
        let connection = connect()?;
        spawn(&connection, &[self.program.as_os_str().as_bytes()], None).map_err(refusal)
    }
}
