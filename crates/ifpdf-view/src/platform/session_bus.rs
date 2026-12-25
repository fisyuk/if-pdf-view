//! The channel between two copies of the program on Linux: a name on the session bus, which takes
//! connections of its own user alone (<https://dbus.freedesktop.org/doc/dbus-daemon.1.html>), and
//! one method. Without a bus every start has its own window.
//!
//! No `org.freedesktop.Application` and no `DBusActivatable`: the desktop would then call the
//! running copy itself, and a file given to a hung one would be lost.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::fdo::Error as Fault;
use zbus::message::{Message, Type};

use crate::Identity;
use crate::copies::{BYTES, Claimed, Given, PATHS, Request, bus_name};

const BUS: &str = "org.freedesktop.DBus";
const BUS_PLACE: &str = "/org/freedesktop/DBus";
/// The number is the protocol's version.
const INTERFACE: &str = "app.ifpdf.view.Copy1";
const PLACE: &str = "/app/ifpdf/view/Copy";
/// `Open(t until, aay paths, s token) → b taken`.
const OPEN: &str = "Open";
/// The longest activation token taken.
const TOKEN: usize = 4096;
/// The longest body of a request: each path with its length and the bytes that align it.
const BODY: usize = BYTES + 8 * PATHS + TOKEN + 64;
/// `RequestName`'s flag, and its answers (<https://dbus.freedesktop.org/doc/dbus-specification.html>).
const DO_NOT_QUEUE: u32 = 4;
const OWNER: u32 = 1;
const IN_QUEUE: u32 = 2;

/// The name of the running copy.
#[derive(Clone, Debug)]
pub(crate) struct Channel {
    name: String,
    /// The bus; none: the session's.
    address: Option<String>,
}

/// The name, or a place in the queue for it, for as long as its connection lives. What is asked
/// before [`Claim::serve`] waits.
#[derive(Debug)]
pub(crate) struct Claim {
    connection: Connection,
    messages: MessageIterator,
}

impl Channel {
    pub(crate) fn of(identity: &Identity) -> Option<Channel> {
        let display = ["WAYLAND_DISPLAY", "DISPLAY"].map(std::env::var_os);
        let display = display.into_iter().flatten().find(|name| !name.is_empty());
        let display = display.unwrap_or_default();
        let flatpak = Path::new(super::flatpak::INFO).exists();
        let name = bus_name(identity, flatpak, &display.to_string_lossy())?;
        Some(Channel {
            name,
            address: None,
        })
    }

    fn connect(&self) -> zbus::Result<Connection> {
        match &self.address {
            Some(address) => Builder::address(address.as_str())?.build(),
            None => Connection::session(),
        }
    }

    /// Asks for the name; the bus's answer.
    fn request(&self, flags: u32) -> zbus::Result<(u32, Claim)> {
        let connection = self.connect()?;
        // Before the name is this copy's, or the first calls would be lost.
        let messages = MessageIterator::from(&connection);
        let body = (self.name.as_str(), flags);
        // zbus's own call of it warns where there is no object server.
        let reply =
            connection.call_method(Some(BUS), BUS_PLACE, Some(BUS), "RequestName", &body)?;
        let answer = reply.body().deserialize()?;
        let claim = Claim {
            connection,
            messages,
        };
        Ok((answer, claim))
    }

    pub(crate) fn claim(&self) -> Claimed<Claim> {
        match self.request(DO_NOT_QUEUE) {
            Ok((OWNER, claim)) => Claimed::Mine(claim),
            Ok(_) => Claimed::Another,
            Err(error) => {
                tracing::info!(%error, "no session bus: every start has its own window");
                Claimed::NoChannel
            }
        }
    }

    /// The name, or a place in the queue for it: the bus gives it to this copy when its owner ends.
    pub(crate) fn queue(&self) -> Option<Claim> {
        match self.request(0) {
            Ok((OWNER | IN_QUEUE, claim)) => Some(claim),
            _ => None,
        }
    }

    /// Gives the request to the running copy and waits for its answer.
    pub(crate) fn give(&self, request: &Request) -> Given {
        let paths = request.paths.iter();
        let paths: Vec<Vec<u8>> = paths
            .map(|path| path.as_os_str().as_bytes().to_vec())
            .collect();
        let token = request.token.as_deref().unwrap_or_default();
        let body = (request.until, paths, token);
        self.ask(|connection, name| {
            connection.call_method(Some(name), PLACE, Some(INTERFACE), OPEN, &body)
        })
    }

    /// What the running copy answers to the `call` of its name.
    fn ask(&self, call: impl FnOnce(&Connection, &str) -> zbus::Result<Message>) -> Given {
        let taken = self.connect().and_then(|connection| {
            let reply = call(&connection, &self.name)?;
            reply.body().deserialize::<bool>()
        });
        match taken {
            Ok(true) => Given::Taken,
            Ok(false) => Given::NotNow,
            Err(zbus::Error::MethodError(name, ..)) if is_gone(&name) => Given::Gone,
            Err(error) => {
                tracing::warn!(%error, "the running copy refused the files");
                Given::Refused
            }
        }
    }
}

/// Whether the error `name` of the bus says that the owner of the name has ended.
fn is_gone(name: &str) -> bool {
    let word = name.strip_prefix("org.freedesktop.DBus.Error.");
    word.is_some_and(|word| ["NoReply", "ServiceUnknown", "NameHasNoOwner"].contains(&word))
}

impl Claim {
    /// Answers every call from now on, on a thread of its own: a sound request by what `take` says,
    /// whether the files are taken; any other with an error, for without an object server zbus
    /// answers nothing.
    pub(crate) fn serve(self, take: impl Fn(Request) -> bool + Send + Sync + 'static) {
        let Claim {
            connection,
            messages,
        } = self;
        let work = move || {
            for message in messages.flatten() {
                if message.message_type() != Type::MethodCall {
                    continue;
                }
                let header = message.header();
                let answered = match read(&message) {
                    Ok(request) => connection.reply(&header, &take(request)),
                    Err(fault) => {
                        tracing::info!(%fault, "a call that is no request");
                        connection.reply_dbus_error(&header, fault)
                    }
                };
                if let Err(error) = answered {
                    tracing::info!(%error, "an answer to another copy is not sent");
                }
            }
        };
        let thread = std::thread::Builder::new().name("other copies".to_string());
        if let Err(error) = thread.spawn(work) {
            tracing::warn!(%error, "no files are taken from other copies");
        }
    }
}

/// The request of a method call.
fn read(message: &Message) -> Result<Request, Fault> {
    let header = message.header();
    let named = |name: Option<&str>, wanted: &str| name == Some(wanted);
    if !named(header.interface().map(|name| name.as_str()), INTERFACE)
        || !named(header.member().map(|name| name.as_str()), OPEN)
    {
        return Err(Fault::UnknownMethod("no such method".to_string()));
    }
    let wrong = |why: &str| Fault::InvalidArgs(why.to_string());
    let body = message.body();
    if body.len() > BODY {
        return Err(wrong("too long"));
    }
    let (until, paths, token): (u64, Vec<Vec<u8>>, String) =
        (body.deserialize()).map_err(|error| wrong(&error.to_string()))?;
    let request = Request {
        until,
        paths: (paths.into_iter())
            .map(|path| PathBuf::from(OsString::from_vec(path)))
            .collect(),
        token: Some(token).filter(|token| !token.is_empty()),
    };
    match request.is_sound() {
        true => Ok(request),
        false => Err(wrong("the paths")),
    }
}


#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;
    use crate::copies::tests::shared;

    struct Bus(Child, Channel);

    impl Bus {
        fn start() -> Bus {
            let mut bus = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("dbus-daemon is installed");
            let mut address = String::new();
            BufReader::new(bus.stdout.take().expect("piped"))
                .read_line(&mut address)
                .expect("its address");
            let channel = Channel {
                name: "app.ifpdf.view.copy_test".to_string(),
                address: Some(address.trim().to_string()),
            };
            Bus(bus, channel)
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn eight_starts() {
        shared::eight_starts(&Bus::start().1);
    }

    #[test]
    fn a_hung_copy() {
        shared::a_hung_copy(&Bus::start().1);
    }

    #[test]
    fn a_copy_that_ends() {
        shared::a_copy_that_ends(&Bus::start().1);
    }

    #[test]
    fn after_no_request() {
        let bus = Bus::start();
        let channel = &bus.1;
        let name = PathBuf::from(OsString::from_vec(b"/tmp/\xFF.pdf".to_vec()));
        shared::after_no_request(channel, name, || {
            let wrong = channel.ask(|connection, name| {
                connection.call_method(Some(name), PLACE, Some(INTERFACE), OPEN, &("a", 1_u32))
            });
            assert_eq!(wrong, Given::Refused);
            let relative = Request {
                until: u64::MAX,
                paths: vec![PathBuf::from("a.pdf")],
                token: None,
            };
            assert_eq!(channel.give(&relative), Given::Refused);
            let later = channel.ask(|connection, name| {
                let later = Some("app.ifpdf.view.Copy2");
                connection.call_method(Some(name), PLACE, later, OPEN, &(1_u64,))
            });
            assert_eq!(later, Given::Refused);
        });
    }
}
