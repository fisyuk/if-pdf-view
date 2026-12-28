//! What the system says of proxies. Each reader tells a list of entries for one address, the
//! first to be taken: `<kind>://<server>[:<port>]`, `direct://` for none.

use std::sync::Arc;
use std::time::Duration;

/// Tells what it finds for an address, as often as it finds something better, within about the
/// time given; nothing when it fails.
pub(crate) type Reader = Arc<dyn Fn(&str, Duration, &dyn Fn(Vec<String>)) + Send + Sync>;

#[cfg(any(windows, test))]
mod list;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::read;
#[cfg(target_os = "macos")]
pub(crate) use macos::read;
#[cfg(windows)]
pub(crate) use windows::read;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn read(_: &str, _: Duration, _: &dyn Fn(Vec<String>)) {}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
