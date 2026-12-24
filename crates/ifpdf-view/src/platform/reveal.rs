//! A file shown in the system's file manager: one an extension found,
//! never a path from a file or a command's settings. The program reads nothing back: it learns only
//! that the system refused, and then calls `failed`, on whatever thread found it. No test calls it:
//! it would open a file manager on the machine.

use std::path::PathBuf;

/// macOS: `NSWorkspace`'s `activateFileViewerSelectingURLs:` with the file's URL, on the
/// interface thread; it answers nothing, so only a path that is not text is a failure.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn reveal(path: PathBuf, failed: impl FnOnce() + Send + 'static) {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSString, NSURL};

    let Some(text) = path.to_str() else {
        failed();
        return;
    };
    let text = NSString::from_str(text);
    // SAFETY: the string, the URL and the array live through the calls; `sharedWorkspace` and
    // `activateFileViewerSelectingURLs:` are called on the interface thread.
    unsafe {
        let urls = NSArray::from_vec(vec![NSURL::fileURLWithPath(&text)]);
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
    }
}

/// Windows: the file's item by `ILCreateFromPathW`, `SHOpenFolderAndSelectItems` with it alone,
/// then `ILFree`, on a thread of its own with COM begun there as `browse` does; a null item or a
/// failed HRESULT is a failure.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub(crate) fn reveal(path: PathBuf, failed: impl FnOnce() + Send + 'static) {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    on_a_thread(failed, move || {
        let apartment = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).cast_unsigned();
        // SAFETY: the path ends in 0 and lives through the calls; the item is freed once, after
        // its last use; COM is ended on this thread only when it began here.
        unsafe {
            let begun = CoInitializeEx(null(), apartment) >= 0;
            let item = ILCreateFromPathW(wide.as_ptr());
            let shown = !item.is_null() && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
            if !item.is_null() {
                ILFree(item);
            }
            if begun {
                CoUninitialize();
            }
            shown
        }
    });
}

/// Linux: the freedesktop file manager interface's `ShowItems` on the session bus, the file's
/// URI and an empty startup id; when that call fails, `xdg-open` of the file's folder as
/// `browse` runs it: not started, or ended with a code other than 0 within 5 seconds, is a
/// failure.
#[cfg(target_os = "linux")]
pub(crate) fn reveal(path: PathBuf, failed: impl FnOnce() + Send + 'static) {
    on_a_thread(failed, move || {
        shown_by_file_manager(&path) || folder_opened(&path)
    });
}

/// `org.freedesktop.FileManager1.ShowItems([uri], "")`; `false` when the call fails.
#[cfg(target_os = "linux")]
fn shown_by_file_manager(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;

    let uri = file_uri(path.as_os_str().as_bytes());
    let call = || -> zbus::Result<()> {
        let connection = zbus::blocking::Connection::session()?;
        connection.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(vec![uri.as_str()], ""),
        )?;
        Ok(())
    };
    call().is_ok()
}

/// A `file:` URI of an absolute path (RFC 8089, 2), every byte but an unreserved one or `/`
/// percent-encoded (RFC 3986, 2.1 and 2.3).
#[cfg(target_os = "linux")]
fn file_uri(path: &[u8]) -> String {
    use std::fmt::Write;

    let mut uri = String::from("file://");
    for &byte in path {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

/// `xdg-open` with the file's folder as its one argument, no shell.
#[cfg(target_os = "linux")]
fn folder_opened(path: &std::path::Path) -> bool {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let Some(folder) = path.parent() else {
        return false;
    };
    let started = Command::new("xdg-open")
        .arg(folder)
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
        .name("reveal".to_string())
        .spawn(move || {
            if !work() {
                fail(&theirs);
            }
        });
    if spawned.is_err() {
        fail(&failed);
    }
}
