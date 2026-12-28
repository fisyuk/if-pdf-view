//! The proxy of Windows: the settings of the person who is signed in, then the script of an
//! office, named there or found in the network.

use std::ffi::c_void;
use std::ptr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A,
    WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS,
    WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_PROXY_INFO,
    WinHttpGetIEProxyConfigForCurrentUser, WinHttpGetProxyForUrl, WinHttpOpen,
};
use windows_sys::core::PWSTR;

use super::list;

/// The manual setting is told first, for a script or its search may take long; the script's
/// answer replaces it, "direct" too, and its failure does not.
pub(crate) fn read(address: &str, _: Duration, tell: &dyn Fn(Vec<String>)) {
    let Some(set) = settings() else { return };
    if let Some(proxy) = &set.proxy {
        let exceptions = set.exceptions.as_deref().unwrap_or_default();
        tell(list::entries(proxy, exceptions, address));
    }
    if (set.detect || set.script.is_some())
        && let Some(entries) = by_script(set.detect, set.script.as_deref(), address)
    {
        tell(entries);
    }
}

/// A string the system gave, freed here.
struct Given(PWSTR);

impl Given {
    fn text(&self) -> Option<String> {
        if self.0.is_null() {
            return None;
        }
        let mut length = 0;
        // SAFETY: the system ends its strings by a zero, and every unit up to it is in the string.
        while unsafe { *self.0.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: `length` units were just read, and nothing writes them.
        let units = unsafe { std::slice::from_raw_parts(self.0, length) };
        Some(String::from_utf16_lossy(units)).filter(|text| !text.is_empty())
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: both functions below give their strings to the caller, to be freed by
            // `GlobalFree`, and each is held by one `Given`.
            unsafe { GlobalFree(self.0.cast()) };
        }
    }
}

struct Set {
    detect: bool,
    script: Option<String>,
    proxy: Option<String>,
    exceptions: Option<String>,
}

fn settings() -> Option<Set> {
    let mut config = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
    // SAFETY: the function fills the structure it is given.
    if unsafe { WinHttpGetIEProxyConfigForCurrentUser(&mut config) } == 0 {
        return None;
    }
    let script = Given(config.lpszAutoConfigUrl);
    let proxy = Given(config.lpszProxy);
    let exceptions = Given(config.lpszProxyBypass);
    Some(Set {
        detect: config.fAutoDetect != 0,
        script: script.text(),
        proxy: proxy.text(),
        exceptions: exceptions.text(),
    })
}

/// The one session of the process, never closed: the found address and the script are kept in it
/// until the computer's address changes
/// (<https://learn.microsoft.com/en-us/windows/win32/winhttp/autoproxy-cache>).
struct Session(*mut c_void);

// SAFETY: a handle belongs to no thread, but one may use it at a time
// (<https://learn.microsoft.com/en-us/windows/win32/winhttp/concurrency-in-winhttp>): the lock of
// `SESSION` is held for the whole call.
unsafe impl Send for Session {}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The answer of the office's script, at the address `script` or, with `detect`, found in the
/// network; none when it fails.
pub(super) fn by_script(detect: bool, script: Option<&str>, address: &str) -> Option<Vec<String>> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let mut kept = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_none() {
        // SAFETY: null names are allowed: no agent, and no proxy for the session itself.
        let session = unsafe {
            WinHttpOpen(
                ptr::null(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        *kept = (!session.is_null()).then_some(Session(session));
    }
    let session = kept.as_ref()?;
    let script = script.map(wide);
    // `fAutoLogonIfChallenged` stays false: no credentials go to a script's server.
    let mut options = WINHTTP_AUTOPROXY_OPTIONS::default();
    if detect {
        options.dwFlags |= WINHTTP_AUTOPROXY_AUTO_DETECT;
        options.dwAutoDetectFlags = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
    }
    if let Some(script) = &script {
        options.dwFlags |= WINHTTP_AUTOPROXY_CONFIG_URL;
        options.lpszAutoConfigUrl = script.as_ptr();
    }
    let address_wide = wide(address);
    let mut info = WINHTTP_PROXY_INFO::default();
    // SAFETY: the session is open and ours alone under the lock; both strings end by a zero and
    // outlive the call, which fills `info`.
    let done =
        unsafe { WinHttpGetProxyForUrl(session.0, address_wide.as_ptr(), &mut options, &mut info) };
    if done == 0 {
        return None;
    }
    let (proxy, _exceptions) = (Given(info.lpszProxy), Given(info.lpszProxyBypass));
    match proxy
        .text()
        .filter(|_| info.dwAccessType != WINHTTP_ACCESS_TYPE_NO_PROXY)
    {
        Some(proxy) => Some(list::entries(&proxy, "", address)),
        None => Some(vec!["direct://".to_string()]),
    }
}
