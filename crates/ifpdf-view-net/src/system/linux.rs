//! The proxy of Linux: the portal's, which knows the desktop's settings in the package and in
//! Flatpak alike
//! (<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.ProxyResolver.html>).
//! Its answer has the form of the entries already. Without a portal nothing is told.

use std::time::Duration;

use zbus::blocking::connection::Builder;

pub(crate) fn read(address: &str, limit: Duration, tell: &dyn Fn(Vec<String>)) {
    if let Ok(entries) = lookup(address, limit) {
        tell(entries);
    }
}

fn lookup(address: &str, limit: Duration) -> zbus::Result<Vec<String>> {
    Builder::session()?
        .method_timeout(limit)
        .build()?
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.ProxyResolver"),
            "Lookup",
            &(address,),
        )?
        .body()
        .deserialize()
}
