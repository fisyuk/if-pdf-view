//! The channel between two copies of the program on Linux: a name on the session bus, which takes
//! connections of its own user alone (<https://dbus.freedesktop.org/doc/dbus-daemon.1.html>), and
//! two methods. Without a bus every start has its own window.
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

use ifpdf_view_commands::Values;

use crate::copies::{BYTES, Claimed, Given, PATHS, Request, bus_name};
use crate::{Identity, NAME, PARAMETERS, VALUE};

const BUS: &str = "org.freedesktop.DBus";
const BUS_PLACE: &str = "/org/freedesktop/DBus";
/// The number is the protocol's version.
const INTERFACE: &str = "app.ifpdf.view.Copy1";
const PLACE: &str = "/app/ifpdf/view/Copy";
/// `Open(t until, aay paths, s token) → b taken`.
const OPEN: &str = "Open";
/// `OpenWith(t until, aay paths, s token, a(ss) values) → b taken`, only for a start with values: a
/// copy of before has no such method and refuses.
const OPEN_WITH: &str = "OpenWith";
/// The longest activation token taken.
const TOKEN: usize = 4096;
/// The longest body of a request: each path, and each name and value, with its length and the bytes
/// that end and align it.
const BODY: usize = BYTES + 8 * PATHS + TOKEN + 64 + PARAMETERS * (NAME + VALUE + 16) + 16;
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
        let (until, values) = (request.until, &request.values);
        self.ask(|connection, name| {
            let (name, of) = (Some(name), Some(INTERFACE));
            if values.is_empty() {
                connection.call_method(name, PLACE, of, OPEN, &(until, paths, token))
            } else {
                let values: Vec<(&str, &str)> = values.iter().collect();
                let body = (until, paths, token, values);
                connection.call_method(name, PLACE, of, OPEN_WITH, &body)
            }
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
    /// whether the files are taken; any other, one with a value for a parameter not `named` too, with
    /// an error, for without an object server zbus answers nothing.
    pub(crate) fn serve(
        self,
        named: Vec<&'static str>,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
    ) {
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
                let answered = match read(&message, &named) {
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

/// The request of a method call, for a program with the parameters `named`.
fn read(message: &Message, named: &[&str]) -> Result<Request, Fault> {
    let header = message.header();
    let ours = header
        .interface()
        .is_some_and(|name| name.as_str() == INTERFACE);
    let member = header.member().filter(|_| ours);
    let with_values = match member.map(|name| name.as_str()) {
        Some(OPEN) => false,
        Some(OPEN_WITH) => true,
        _ => return Err(Fault::UnknownMethod("no such method".to_string())),
    };
    let wrong = |why: &str| Fault::InvalidArgs(why.to_string());
    let body = message.body();
    if body.len() > BODY {
        return Err(wrong("too long"));
    }
    type Plain = (u64, Vec<Vec<u8>>, String);
    type With = (u64, Vec<Vec<u8>>, String, Vec<(String, String)>);
    let (until, paths, token, values) = if with_values {
        // Without the words of the library, which no rule keeps a value out of.
        (body.deserialize::<With>()).map_err(|_| wrong("no such arguments"))?
    } else {
        let (until, paths, token) =
            (body.deserialize::<Plain>()).map_err(|error| wrong(&error.to_string()))?;
        (until, paths, token, Vec::new())
    };
    let request = Request {
        until,
        paths: (paths.into_iter())
            .map(|path| PathBuf::from(OsString::from_vec(path)))
            .collect(),
        token: Some(token).filter(|token| !token.is_empty()),
        values: Values::new(values),
    };
    match request.is_for(named) {
        true => Ok(request),
        false => Err(wrong("the paths or the values")),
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
                ..Request::default()
            };
            assert_eq!(channel.give(&relative), Given::Refused);
            let later = channel.ask(|connection, name| {
                let later = Some("app.ifpdf.view.Copy2");
                connection.call_method(Some(name), PLACE, later, OPEN, &(1_u64,))
            });
            assert_eq!(later, Given::Refused);
        });
    }

    #[test]
    fn a_start_with_values() {
        shared::a_start_with_values(&Bus::start().1);
    }

    /// a start without values calls the method a copy of before has.
    #[test]
    fn a_start_without_values() {
        let bus = Bus::start();
        let Claimed::Mine(claim) = bus.1.claim() else {
            panic!("the channel is not free");
        };
        std::thread::scope(|scope| {
            let request = Request {
                paths: vec![PathBuf::from("/tmp/a.pdf")],
                ..Request::default()
            };
            let channel = &bus.1;
            let given = scope.spawn(move || channel.give(&request));
            let mut messages = claim.messages.flatten();
            let call = messages.find(|message| message.message_type() == Type::MethodCall);
            let call = call.expect("a call");
            let header = call.header();
            // Answered first: a start still waiting would keep a failed test from its end.
            claim.connection.reply(&header, &true).expect("answered");
            assert_eq!(given.join().expect("a start"), Given::Taken);
            assert_eq!(header.member().map(|name| name.as_str()), Some("Open"));
            let signature = call.body().signature().to_string();
            assert_eq!(signature.trim_matches(['(', ')']), "taays");
        });
    }
}
