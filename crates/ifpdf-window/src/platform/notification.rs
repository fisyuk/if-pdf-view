//! A notification of the desktop, by which a start that failed is told on Linux,
//! and an end for want of a graphics device. Without a bus, or with nobody on it that shows
//! notifications, nothing is told but by standard error and the log.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::zvariant::Value;

use crate::Identity;

/// The longest wait for one answer.
const ANSWER: Duration = Duration::from_secs(10);

pub(crate) fn show(identity: &Identity, title: &str, text: &str) {
    let shown = match Path::new(super::flatpak::INFO).exists() {
        true => by_portal(title, text),
        false => by_desktop(identity, title, text),
    };
    if let Err(error) = shown
        && let Some(log) = crate::program_log::current()
    {
        log.tell(tracing::Level::WARN, &format!("no notification: {error}"));
    }
}

fn connect() -> zbus::Result<Connection> {
    Builder::session()?.method_timeout(ANSWER).build()
}

/// The portal's, which outlasts the program
/// (<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Notification.html>).
fn by_portal(title: &str, text: &str) -> zbus::Result<()> {
    let notification = HashMap::from([
        ("title", Value::from(title)),
        ("body", Value::from(text)),
        ("priority", Value::from("urgent")),
    ]);
    connect()?
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Notification"),
            "AddNotification",
            &("start-failed", notification),
        )
        .map(drop)
}

/// The desktop's own (<https://specifications.freedesktop.org/notification/latest/protocol.html>).
fn by_desktop(identity: &Identity, title: &str, text: &str) -> zbus::Result<()> {
    const NAME: &str = "org.freedesktop.Notifications";
    const PLACE: &str = "/org/freedesktop/Notifications";
    let connection = connect()?;
    let able = connection.call_method(Some(NAME), PLACE, Some(NAME), "GetCapabilities", &())?;
    let able: Vec<String> = able.body().deserialize()?;
    let text = match able.iter().any(|able| able == "body-markup") {
        true => (text.replace('&', "&amp;"))
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
        false => text.to_string(),
    };
    let id = identity.app_id.unwrap_or_default();
    // The urgency 2 is "critical", the timeout 0 "never expires".
    let hints = HashMap::from([
        ("urgency", Value::from(2_u8)),
        ("desktop-entry", Value::from(id)),
    ]);
    let actions: [&str; 0] = [];
    let body = (
        identity.name.as_str(),
        0_u32,
        id,
        title,
        text,
        &actions[..],
        hints,
        0_i32,
    );
    connection
        .call_method(Some(NAME), PLACE, Some(NAME), "Notify", &body)
        .map(drop)
}
