//! A file of the program's own handed to the system: the checked package of an update,
//! on the thread of the job that checked it, and the list of
//! licenses ([`crate::licenses`]), on one of its own. The program ends after a package, so each way
//! returns only once the system has the file. No test calls it: it would open a program on the
//! machine.

use std::fs::File;
use std::path::Path;

use ifpdf_view_commands::updates::Handed;

/// macOS: `NSWorkspace`'s `openURL:` with the file, as `browse` opens an address.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn open(package: &Path, _held: File) -> Handed {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    let Some(path) = package.to_str() else {
        return Handed::Refused(package.display().to_string());
    };
    let path = NSString::from_str(path);
    // SAFETY: the string and the address made of it live through the calls; `sharedWorkspace`
    // and `openURL:` may be called from any thread.
    let opened = unsafe {
        let url = NSURL::fileURLWithPath(&path);
        NSWorkspace::sharedWorkspace().openURL(&url)
    };
    match opened {
        true => Handed::Opened,
        // It gives no reason of its own.
        false => Handed::Refused(package.display().to_string()),
    }
}

/// Windows: `ShellExecuteExW` with "open", which returns once the process that opens the file is
/// made, a setup its own: until then the file is held against writing.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub(crate) fn open(package: &Path, held: File) -> Handed {
    use std::os::windows::ffi::OsStrExt as _;
    use std::ptr::null;

    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    // The person said no to the system's question
    // (https://learn.microsoft.com/en-us/windows/win32/debug/system-error-codes--1000-1299-).
    const CANCELED: i32 = 1223;

    let file: Vec<u16> = package.as_os_str().encode_wide().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    let mut asked = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    let apartment = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).cast_unsigned();
    // SAFETY: the strings end in 0 and live through the call; the structure has its size; COM is
    // ended on this thread only when it began here.
    let opened = unsafe {
        let begun = CoInitializeEx(null(), apartment) >= 0;
        let opened = match ShellExecuteExW(&raw mut asked) {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        };
        if begun {
            CoUninitialize();
        }
        opened
    };
    drop(held);
    match opened {
        Ok(()) => Handed::Opened,
        Err(error) if error.raw_os_error() == Some(CANCELED) => Handed::Canceled,
        Err(error) => Handed::Refused(error.to_string()),
    }
}

/// Linux: `OpenFile` of the desktop portal's OpenURI with the file's descriptor, its
/// answer waited for on the request's own object. Where
/// nothing opens the file, GNOME says so in a dialog of its own, whose only way out is Cancel:
/// the answer is then the one of a person who canceled,
/// so each answer but "opened" is the same to the caller.
#[cfg(target_os = "linux")]
pub(crate) fn open(_package: &Path, held: File) -> Handed {
    use std::collections::HashMap;

    use zbus::blocking::{Connection, MessageIterator};
    use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};
    use zbus::{MatchRule, message::Type};

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    let ask = || -> zbus::Result<u32> {
        let connection = Connection::session()?;
        // Before the call, for the answer may come before the call returns.
        let answers = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.freedesktop.portal.Request")?
            .member("Response")?
            .build();
        let answers = MessageIterator::for_match_rule(answers, &connection, None)?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = connection.call_method(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.OpenURI"),
            "OpenFile",
            &("", Fd::from(&held), options),
        )?;
        let request: OwnedObjectPath = reply.body().deserialize()?;
        for answer in answers {
            let answer = answer?;
            if answer.header().path().map(|path| path.as_str()) == Some(request.as_str()) {
                let (code, _): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize()?;
                return Ok(code);
            }
        }
        Err(zbus::Error::InvalidReply)
    };
    match ask() {
        Ok(0) => Handed::Opened,
        Ok(code) => {
            tracing::info!(code, "the desktop portal opened nothing");
            Handed::NoProgram
        }
        // No portal here, one without OpenURI, or one that refuses: nothing opens the file.
        Err(zbus::Error::MethodError(name, words, _)) => {
            tracing::info!(
                name = name.as_str(),
                ?words,
                "no desktop portal opens the file"
            );
            Handed::NoProgram
        }
        Err(error) => Handed::Refused(error.to_string()),
    }
}
