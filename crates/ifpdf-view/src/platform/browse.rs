//! An address handed to the system's browser, owned: made
//! by code, or a report's link of the report service's own origin. The program
//! asks nothing of the network itself and reads nothing back: it learns only that the system
//! refused, and then calls `failed`, on whatever thread found it. No test calls it: it would
//! open a browser on the machine.

/// macOS: `NSWorkspace`'s `openURL:` on the interface thread; `false` is a failure.
///
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn browse(address: String, failed: impl FnOnce() + Send + 'static) {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    let text = NSString::from_str(&address);
    // SAFETY: the string and the address made of it live through the calls, an answer of nil
    // is a failure; `sharedWorkspace` and `openURL:` are called on the interface thread, and
    // may be called from any.
    let opened = unsafe { NSURL::URLWithString(&text) }
        .is_some_and(|url| unsafe { NSWorkspace::sharedWorkspace().openURL(&url) });
    if !opened {
        failed();
    }
}

/// Windows: `ShellExecuteW` with "open", on a thread of its own with COM begun there, for the
/// call waits for the browser to start; 32 or less is a failure.
///
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub(crate) fn browse(address: String, failed: impl FnOnce() + Send + 'static) {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    on_a_thread(failed, move || {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, file) = (wide("open"), wide(&address));
        let apartment = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).cast_unsigned();
        // SAFETY: the strings end in 0 and live through the call; no window owns it; COM is
        // ended on this thread only when it began here.
        unsafe {
            let begun = CoInitializeEx(null(), apartment) >= 0;
            let instance = ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
            if begun {
                CoUninitialize();
            }
            instance as isize > 32
        }
    });
}

/// Linux: `xdg-open` with the address as its one argument, no shell, waited for on a thread
/// of its own: not started, or ended with a code other than 0 within 5 seconds, is a failure;
/// after that it is waited for in silence, for it may stay as long as the browser it started.
///
#[cfg(target_os = "linux")]
pub(crate) fn browse(address: String, failed: impl FnOnce() + Send + 'static) {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    on_a_thread(failed, move || {
        let started = Command::new("xdg-open")
            .arg(&address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = started else {
            return false;
        };
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => return false,
            }
        }
        let _ = child.wait();
        true
    });
}

/// `work` on a thread of its own, `failed` when it says `false` or the thread does not start.
#[cfg(any(target_os = "windows", target_os = "linux"))]
fn on_a_thread(
    failed: impl FnOnce() + Send + 'static,
    work: impl FnOnce() -> bool + Send + 'static,
) {
    use std::sync::{Arc, Mutex, PoisonError};

    fn fail<F: FnOnce()>(failed: &Mutex<Option<F>>) {
        let taken = failed.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(failed) = taken {
            failed();
        }
    }
    let failed = Arc::new(Mutex::new(Some(failed)));
    let theirs = Arc::clone(&failed);
    let spawned = std::thread::Builder::new()
        .name("browse".to_string())
        .spawn(move || {
            if !work() {
                fail(&theirs);
            }
        });
    if spawned.is_err() {
        fail(&failed);
    }
}
