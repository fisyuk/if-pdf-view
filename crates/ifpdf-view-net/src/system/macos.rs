//! The proxy of macOS: `CFNetwork` applies the exceptions, and runs the script of an office.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::Duration;

use objc2_cf_network::{
    CFNetworkCopyProxiesForURL, CFNetworkCopySystemProxySettings,
    CFNetworkExecuteProxyAutoConfigurationURL, kCFProxyAutoConfigurationURLKey,
    kCFProxyHostNameKey, kCFProxyPortNumberKey, kCFProxyTypeHTTP, kCFProxyTypeHTTPS,
    kCFProxyTypeKey, kCFProxyTypeNone, kCFProxyTypeSOCKS,
};
use objc2_core_foundation::{
    CFArray, CFDictionary, CFError, CFNumber, CFRetained, CFRunLoop, CFStreamClientContext,
    CFString, CFType, CFURL,
};

type Entry = CFDictionary<CFString, CFType>;

pub(crate) fn read(address: &str, limit: Duration, tell: &dyn Fn(Vec<String>)) {
    // SAFETY: the function takes nothing, and gives a dictionary we own or none.
    if let Some(settings) = unsafe { CFNetworkCopySystemProxySettings() } {
        tell(by_settings(&settings, address, limit));
    }
}

/// The entries of `settings`, a dictionary of the system's form, for `address`; a script in them
/// that fails, or gives no answer within `limit`, adds none.
pub(super) fn by_settings(settings: &CFDictionary, address: &str, limit: Duration) -> Vec<String> {
    let Some(address) = CFURL::from_string(None, &CFString::from_str(address), None) else {
        return Vec::new();
    };
    // SAFETY: `settings` is a dictionary of proxy settings, which the function looks up by keys.
    let list = unsafe { CFNetworkCopyProxiesForURL(&address, settings) };
    let mut out = Vec::new();
    for entry in entries(&list) {
        // SAFETY: a constant of the framework.
        let script = entry.get(unsafe { kCFProxyAutoConfigurationURLKey });
        match script.and_then(|script| script.downcast::<CFURL>().ok()) {
            Some(script) => out.extend(by_script(&script, &address, limit).unwrap_or_default()),
            None => out.extend(text(&entry)),
        }
    }
    out
}

fn entries(list: &CFArray) -> Vec<CFRetained<Entry>> {
    // SAFETY: both functions that give such a list document it as an array of dictionaries with
    // the `kCFProxy…Key` strings as their keys.
    let list: &CFArray<Entry> = unsafe { list.cast_unchecked() };
    list.iter().collect()
}

/// An entry in the form of `system.rs`; none for a kind we cannot ask. The kind "HTTPS" is a proxy
/// for HTTPS addresses, asked by `CONNECT` as the other.
fn text(entry: &Entry) -> Option<String> {
    // SAFETY: constants of the framework, here and below.
    let kind = entry.get(unsafe { kCFProxyTypeKey })?;
    let kind = kind.downcast_ref::<CFString>()?;
    let [http, https, socks, none] = unsafe {
        [
            kCFProxyTypeHTTP,
            kCFProxyTypeHTTPS,
            kCFProxyTypeSOCKS,
            kCFProxyTypeNone,
        ]
    };
    let scheme = if kind == http || kind == https {
        "http"
    } else if kind == socks {
        "socks5h"
    } else if kind == none {
        return Some("direct://".to_string());
    } else {
        return None;
    };
    // SAFETY: as above.
    let (host_key, port_key) = unsafe { (kCFProxyHostNameKey, kCFProxyPortNumberKey) };
    let host = entry.get(host_key)?;
    let host = host.downcast_ref::<CFString>()?.to_string();
    let host = match host.contains(':') && !host.starts_with('[') {
        true => format!("[{host}]"),
        false => host,
    };
    let port = entry.get(port_key);
    let port = port.and_then(|port| port.downcast_ref::<CFNumber>()?.as_i64());
    Some(match port {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// What the script told, set by [`told`].
type Told = RefCell<Option<Vec<String>>>;

/// Takes the script's answer; an error of it leaves nothing told.
unsafe extern "C-unwind" fn told(
    info: NonNull<c_void>,
    list: NonNull<CFArray>,
    error: *mut CFError,
) {
    if error.is_null() {
        // SAFETY: `info` is the `Told` of `by_script`, which waits on this thread, and `list` lives for the
        // call when there is no error.
        let (told, list) = unsafe { (info.cast::<Told>().as_ref(), list.as_ref()) };
        *told.borrow_mut() = Some(entries(list).iter().filter_map(|e| text(e)).collect());
    }
    if let Some(here) = CFRunLoop::current() {
        here.stop();
    }
}

/// Runs the office's `script` for `address`; none when it fails or `limit` passes.
fn by_script(script: &CFURL, address: &CFURL, limit: Duration) -> Option<Vec<String>> {
    let here = CFRunLoop::current()?;
    let found: Told = RefCell::new(None);
    let mut context = CFStreamClientContext {
        version: 0,
        info: (&raw const found).cast_mut().cast(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    // SAFETY: the context is copied by the call; `found` outlives the source, which is invalidated
    // below before this function ends, and `told` is called by this thread's run loop alone.
    let source = unsafe {
        CFNetworkExecuteProxyAutoConfigurationURL(
            script,
            address,
            Some(told),
            NonNull::from(&mut context),
        )
    };
    // A mode of our own: nothing else of this thread's run loop runs here.
    let mode = CFString::from_static_str("app.ifpdf.view.proxy");
    here.add_source(Some(&source), Some(&mode));
    CFRunLoop::run_in_mode(Some(&mode), limit.as_secs_f64(), false);
    source.invalidate();
    found.take()
}
