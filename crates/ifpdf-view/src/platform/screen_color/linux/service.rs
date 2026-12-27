//! The displays' profiles from the desktop's color service,
//! a name on the system bus. The properties are those of its interfaces
//! (<https://github.com/hughsie/colord/blob/main/src/org.freedesktop.ColorManager.Device.xml>,
//! <https://github.com/hughsie/colord/blob/main/src/org.freedesktop.ColorManager.Profile.xml>).

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use zbus::MessageStream;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
// The trait by which zbus gives its signals, by the path its own macros use; without it they would take
// a thread of View's.
use zbus::export::futures_core::Stream as _;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::super::Reader;

const SERVICE: &str = "org.freedesktop.ColorManager";
const PLACE: &str = "/org/freedesktop/ColorManager";
const DEVICE: &str = "org.freedesktop.ColorManager.Device";
const PROFILE: &str = "org.freedesktop.ColorManager.Profile";

/// The longest wait for one answer.
const LIMIT: Duration = Duration::from_secs(5);

/// The signals kept until a look: the bus's thread waits for room beyond them.
const SIGNALS: usize = 1024;

/// A display's device that is on and of this person.
pub(super) struct Device {
    /// The connector's name, the output's in Wayland.
    pub(super) connector: String,
    /// The default profile; none where it has none.
    pub(super) profile: Option<Named>,
}

/// A profile as the service names it.
pub(super) struct Named {
    pub(super) file: PathBuf,
    pub(super) title: String,
    /// Nobody chose or measured it: from the display's own data block, a standard space, or the firmware.
    pub(super) made: bool,
}

impl Named {
    /// The name of its file.
    pub(super) fn stem(&self) -> String {
        let stem = self.file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
}

/// The color service, asked at a look.
pub(super) struct Service {
    reader: Reader,
    /// The connection, from the first look that got one, and the service's signals.
    bus: Option<(Connection, MessageStream)>,
    /// A failure is in the log: the next one, alike, is not.
    said: bool,
}

/// Wakes the reader at a signal.
struct Look(Reader);

impl Wake for Look {
    fn wake(self: Arc<Self>) {
        self.0.look();
    }
}

impl Service {
    pub(super) fn new(reader: &Reader) -> Service {
        Service {
            reader: reader.clone(),
            bus: None,
            said: false,
        }
    }

    /// The displays' devices; none if the service does not answer, and the next look tries it again.
    pub(super) fn devices(&mut self) -> Vec<Device> {
        match self.read() {
            Ok(devices) => {
                self.said = false;
                devices
            }
            Err(error) => {
                self.bus = None;
                if !std::mem::replace(&mut self.said, true) {
                    tracing::info!(%error, "the color service does not answer");
                }
                Vec::new()
            }
        }
    }

    fn read(&mut self) -> zbus::Result<Vec<Device>> {
        let (bus, signals) = match &mut self.bus {
            Some(bus) => bus,
            none => none.insert(connect()?),
        };
        // Before the questions: a change during them asks for one more look.
        let look = Waker::from(Arc::new(Look(self.reader.clone())));
        let mut context = Context::from_waker(&look);
        while let Poll::Ready(signal) = Pin::new(&mut *signals).poll_next(&mut context) {
            signal.ok_or_else(|| {
                zbus::Error::Failure("the bus closed the connection".to_string())
            })??;
        }
        let me = rustix::process::getuid().as_raw();
        let mut devices = Vec::new();
        let displays: Vec<OwnedObjectPath> =
            call(bus, PLACE, SERVICE, "GetDevicesByKind", &("display",))?;
        for place in displays {
            let mut told = properties(bus, &place, DEVICE)?;
            let connector = metadata(&mut told).remove("XRANDR_name");
            let on = take::<bool>(&mut told, "Enabled") == Some(true);
            let mine = take::<u32>(&mut told, "Owner") == Some(me);
            if let Some(connector) = connector.filter(|_| on && mine) {
                let profile = default(bus, &place)?;
                devices.push(Device { connector, profile });
            }
        }
        Ok(devices)
    }
}

/// The system bus, and every signal of the service on it.
fn connect() -> zbus::Result<(Connection, MessageStream)> {
    let bus = Builder::system()?.method_timeout(LIMIT).build()?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(SERVICE)?
        .build();
    let signals = MessageStream::for_match_rule(rule, bus.inner(), Some(SIGNALS));
    let signals = zbus::block_on(signals)?;
    Ok((bus, signals))
}

fn call<T>(
    bus: &Connection,
    place: &str,
    interface: &str,
    method: &str,
    body: &(impl zbus::export::serde::Serialize + zbus::zvariant::DynamicType),
) -> zbus::Result<T>
where
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let reply = bus.call_method(Some(SERVICE), place, Some(interface), method, body)?;
    reply.body().deserialize()
}

type Properties = HashMap<String, OwnedValue>;

fn properties(bus: &Connection, place: &OwnedObjectPath, of: &str) -> zbus::Result<Properties> {
    let all = "org.freedesktop.DBus.Properties";
    call(bus, place.as_str(), all, "GetAll", &(of,))
}

fn take<T: TryFrom<OwnedValue>>(told: &mut Properties, name: &str) -> Option<T> {
    T::try_from(told.remove(name)?).ok()
}

fn metadata(told: &mut Properties) -> HashMap<String, String> {
    take(told, "Metadata").unwrap_or_default()
}

/// The default profile of the device `place`, by the qualifier for any use: the first of the list of its
/// profiles is not always it.
fn default(bus: &Connection, place: &OwnedObjectPath) -> zbus::Result<Option<Named>> {
    let asked = call(
        bus,
        place.as_str(),
        DEVICE,
        "GetProfileForQualifiers",
        &(vec!["*"],),
    );
    let profile: OwnedObjectPath = match asked {
        // The service's own answer for a device without one.
        Err(zbus::Error::MethodError(..)) => return Ok(None),
        asked => asked?,
    };
    let mut told = properties(bus, &profile, PROFILE)?;
    let title: String = take(&mut told, "Title").unwrap_or_default();
    // The sources of a profile the desktop makes by itself, and the title of the firmware's.
    //
    let source = metadata(&mut told).remove("DATA_source");
    let made = matches!(source.as_deref(), Some("edid" | "standard"))
        || title == "Factory calibrated (sRGB)";
    let file: String = take(&mut told, "Filename").unwrap_or_default();
    Ok(Some(Named {
        file: PathBuf::from(file),
        title,
        made,
    }))
}
