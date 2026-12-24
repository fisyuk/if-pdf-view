//! What each system does its own way when the program replaces itself:
//! the start of the new version, the volume's
//! kind and, on Windows, the uninstall key. The rest is `ifpdf_view_updates::replace`.

use std::io;
use std::path::Path;

use ifpdf_view_updates::replace::{Os, Started};

/// This system.
pub(crate) struct Here;

/// The program's running file as the system has it; on Windows without the long form of a path,
/// which a setup does not take.
pub(crate) fn program() -> Option<std::path::PathBuf> {
    let file = std::env::current_exe().ok()?;
    match cfg!(windows) {
        true => Some(file),
        false => file.canonicalize().ok(),
    }
}

#[cfg(target_os = "macos")]
impl Os for Here {
    /// By `NSWorkspace`, so that Launch Services knows the program, as a new instance.
    #[allow(unsafe_code)]
    fn start(&self, place: &Path, _program: &Path) -> io::Result<Box<dyn Started>> {
        use std::sync::{Arc, Mutex};

        use block2::RcBlock;
        use objc2::msg_send;
        use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
        use objc2_foundation::{NSError, NSString, NSURL};

        let path = place.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
        let answer = Arc::new(Mutex::new(macos::Answer::None));
        let told = answer.clone();
        let done = RcBlock::new(
            move |application: *mut NSRunningApplication, error: *mut NSError| {
                // SAFETY: each is null or an object that lives through the call of the block.
                let (application, error) = unsafe { (application.as_ref(), error.as_ref()) };
                let answer = match (application, error) {
                    (Some(application), _) => {
                        // SAFETY: a property of the type `pid_t`, an `i32`, read on any thread.
                        macos::Answer::of(unsafe { msg_send![application, processIdentifier] })
                    }
                    (None, Some(error)) => {
                        macos::Answer::Refused(error.localizedDescription().to_string())
                    }
                    (None, None) => macos::Answer::Refused(String::new()),
                };
                *told.lock().unwrap_or_else(|broken| broken.into_inner()) = answer;
            },
        );
        // SAFETY: the address, the configuration and the block live through the call, which
        // copies the block; `NSWorkspace` may be called from any thread.
        //
        unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            let configuration = NSWorkspaceOpenConfiguration::configuration();
            configuration.setCreatesNewApplicationInstance(true);
            NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
                &url,
                &configuration,
                Some(&done),
            );
        }
        Ok(Box::new(macos::Opened(answer)))
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use ifpdf_view_updates::replace::Started;
    use rustix::process::{Pid, Signal, kill_process, test_kill_process};

    /// What `NSWorkspace` answered.
    pub(super) enum Answer {
        /// Nothing yet: a window of the system may stand before the person.
        None,
        Runs(Pid),
        /// It runs no more.
        Ended,
        Refused(String),
    }

    impl Answer {
        /// The program by the number `NSRunningApplication` has for it: -1 once it has ended
        /// (https://developer.apple.com/documentation/appkit/nsrunningapplication/processidentifier).
        /// No such number may reach `kill`: 0 and below stand there for many processes, -1 for
        /// every one of the person's (https://man7.org/linux/man-pages/man2/kill.2.html).
        pub(super) fn of(process: i32) -> Answer {
            let process = Some(process).filter(|process| *process > 0);
            match process.and_then(Pid::from_raw) {
                Some(process) => Answer::Runs(process),
                None => Answer::Ended,
            }
        }
    }

    pub(super) struct Opened(pub(super) Arc<Mutex<Answer>>);

    impl Opened {
        fn process(&self) -> Option<Pid> {
            match *self.0.lock().unwrap_or_else(|broken| broken.into_inner()) {
                Answer::Runs(process) => Some(process),
                _ => None,
            }
        }
    }

    #[test]
    fn a_program_that_has_ended_has_no_number_to_end() {
        assert!(
            [-1, 0]
                .map(Answer::of)
                .iter()
                .all(|of| matches!(of, Answer::Ended))
        );
        assert!(
            matches!(Answer::of(1), Answer::Runs(process) if process.as_raw_nonzero().get() == 1)
        );
    }

    impl Started for Opened {
        fn answered(&mut self) -> bool {
            !matches!(
                *self.0.lock().unwrap_or_else(|broken| broken.into_inner()),
                Answer::None
            )
        }

        /// By the process number: `NSRunningApplication` goes on saying what it said until the
        /// main run loop turns, and the helper turns none.
        fn ended(&mut self) -> bool {
            match &*self.0.lock().unwrap_or_else(|broken| broken.into_inner()) {
                Answer::None => false,
                Answer::Runs(process) => test_kill_process(*process).is_err(),
                Answer::Ended | Answer::Refused(_) => true,
            }
        }

        fn end(&mut self) {
            let Some(process) = self.process() else {
                return;
            };
            let _ = kill_process(process, Signal::KILL);
            let until = Instant::now() + Duration::from_secs(5);
            while test_kill_process(process).is_ok() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn why(&self) -> Option<String> {
            match &*self.0.lock().unwrap_or_else(|broken| broken.into_inner()) {
                Answer::Refused(words) => Some(words.clone()),
                _ => None,
            }
        }
    }
}

#[cfg(target_os = "windows")]
impl Os for Here {
    fn start(&self, place: &Path, program: &Path) -> io::Result<Box<dyn Started>> {
        ifpdf_view_updates::replace::Direct.start(place, program)
    }

    fn is_remote(&self, place: &Path) -> bool {
        windows::is_remote(place)
    }

    fn uninstall(&self, folder: &Path) -> Vec<ifpdf_view_updates::replace::Uninstall> {
        windows::uninstall(folder)
    }

    fn set_version(&self, key: &str, version: &str) -> io::Result<()> {
        windows::set_version(key, version)
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod windows {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Path, PathBuf, Prefix};
    use std::ptr::{null, null_mut};

    use ifpdf_view_updates::replace::Uninstall;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
    };

    /// Where the programs of one person are listed. An administrator's copy is in `HKLM`, and is
    /// not this program's to replace.
    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    /// `DRIVE_REMOTE`
    /// (https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew).
    const REMOTE: u32 = 4;

    fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        text.as_ref().encode_wide().chain([0]).collect()
    }

    pub(super) fn is_remote(place: &Path) -> bool {
        let Some(std::path::Component::Prefix(prefix)) = place.components().next() else {
            return false;
        };
        match prefix.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                let root = wide(format!("{}:\\", char::from(letter)));
                // SAFETY: the string ends in 0 and lives through the call.
                unsafe { GetDriveTypeW(root.as_ptr()) == REMOTE }
            }
            _ => false,
        }
    }

    /// The text `value` of the key `key` under the list; none without one.
    fn text(key: &str, value: &str) -> Option<OsString> {
        let (path, value) = (wide(format!(r"{LIST}\{key}")), wide(value));
        let mut buffer = vec![0u16; 1 << 15];
        let mut size = u32::try_from(buffer.len() * 2).ok()?;
        // SAFETY: the strings end in 0; the buffer has `size` bytes; all live through the call,
        // which ends the text it writes in 0.
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if read != ERROR_SUCCESS {
            return None;
        }
        let end = buffer.iter().position(|unit| *unit == 0)?;
        Some(OsString::from_wide(buffer.get(..end)?))
    }

    /// The keys whose `InstallLocation` is `folder`.
    pub(super) fn uninstall(folder: &Path) -> Vec<Uninstall> {
        let same = |location: OsString| {
            // As the system compares names of files; a setup may write a last `\` or quotes.
            let plain = |path: &Path| {
                let text = path.to_string_lossy().replace('"', "");
                text.trim_end_matches('\\').to_lowercase()
            };
            plain(&PathBuf::from(location)) == plain(folder)
        };
        names()
            .into_iter()
            .filter_map(|key| {
                same(text(&key, "InstallLocation")?).then_some(())?;
                let version = text(&key, "DisplayVersion")?.into_string().ok()?;
                Some(Uninstall { key, version })
            })
            .collect()
    }

    fn names() -> Vec<String> {
        let list = wide(LIST);
        let mut open: HKEY = null_mut();
        // SAFETY: the string ends in 0; the key is closed below, after its last use.
        let opened =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, list.as_ptr(), 0, KEY_READ, &raw mut open) };
        if opened != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut names = Vec::new();
        for index in 0.. {
            // A key's name has 255 characters at the most
            // (https://learn.microsoft.com/en-us/windows/win32/sysinfo/registry-element-size-limits).
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            // SAFETY: the buffer has `length` characters; the other pointers may be null.
            let read = unsafe {
                RegEnumKeyExW(
                    open,
                    index,
                    name.as_mut_ptr(),
                    &raw mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if read != ERROR_SUCCESS {
                break;
            }
            let name = name.get(..length as usize).unwrap_or_default();
            names.extend(String::from_utf16(name).ok());
        }
        // SAFETY: opened above, and not used after.
        unsafe { RegCloseKey(open) };
        names
    }

    pub(super) fn set_version(key: &str, version: &str) -> io::Result<()> {
        let (path, name, value) = (
            wide(format!(r"{LIST}\{key}")),
            wide("DisplayVersion"),
            wide(version),
        );
        // SAFETY: the strings end in 0 and live through the call; the size is the value's in
        // bytes with its 0.
        let written = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        match written {
            ERROR_SUCCESS => Ok(()),
            code => Err(io::Error::from_raw_os_error(code.cast_signed())),
        }
    }


    #[test]
    fn a_key_is_found_by_its_folder() {
        use windows_sys::Win32::System::Registry::{RegCreateKeyW, RegDeleteTreeW};

        fn set(key: &str, name: &str, text: &str) {
            let (path, name, text) = (wide(format!(r"{LIST}\{key}")), wide(name), wide(text));
            // SAFETY: as in `set_version`.
            let written = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    path.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    text.as_ptr().cast(),
                    (text.len() * 2) as u32,
                )
            };
            assert_eq!(written, ERROR_SUCCESS);
        }
        /// A key of the test's own, deleted on every way out.
        struct Key(String);
        impl Key {
            fn new(name: String) -> Key {
                let path = wide(format!(r"{LIST}\{name}"));
                let mut open: HKEY = null_mut();
                // SAFETY: the string ends in 0; the key is closed at once.
                let made = unsafe {
                    let made = RegCreateKeyW(HKEY_CURRENT_USER, path.as_ptr(), &raw mut open);
                    RegCloseKey(open);
                    made
                };
                assert_eq!(made, ERROR_SUCCESS);
                Key(name)
            }
        }
        impl Drop for Key {
            fn drop(&mut self) {
                let path = wide(format!(r"{LIST}\{}", self.0));
                // SAFETY: the string ends in 0; the name is not empty, so the list itself stays.
                unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
            }
        }

        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let name = format!(
            "ifpdf-test-{}-{}",
            std::process::id(),
            now.unwrap().as_nanos()
        );
        let keys = ["", "-other"].map(|end| Key::new(format!("{name}{end}")));
        for (key, folder) in keys.iter().zip([r"\PROGRAMS\", r" other\"]) {
            set(&key.0, "InstallLocation", &format!(r"C:\{name}{folder}"));
            set(&key.0, "DisplayVersion", "0.2.0");
        }
        let folder = PathBuf::from(format!(r"C:\{name}\Programs"));
        let found = |version: &str| {
            vec![Uninstall {
                key: name.clone(),
                version: version.to_string(),
            }]
        };
        assert_eq!(uninstall(&folder), found("0.2.0"));
        set_version(&name, "0.1.0").unwrap();
        assert_eq!(uninstall(&folder), found("0.1.0"));
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Os for Here {
    fn start(&self, place: &Path, program: &Path) -> io::Result<Box<dyn Started>> {
        ifpdf_view_updates::replace::Direct.start(place, program)
    }
}
