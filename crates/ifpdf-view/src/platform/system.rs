//! The run's facts read from the system for the timing log:
//! the calling thread's priority class (macOS) and the process's resident memory. A system
//! without a reader gives `None`, and the log leaves the field out. For the About window,
//! the system's name and version.

/// The system's name and version as a person knows them: `macOS 27.0`, `Windows 11 (26100)`,
/// `Ubuntu 24.04 LTS`, `Ubuntu 26.04.1 LTS (Flatpak)`; the bare name when the version cannot be
/// read.
pub(crate) fn name() -> String {
    #[cfg(target_os = "macos")]
    {
        macos::name()
    }
    #[cfg(target_os = "linux")]
    {
        linux::name()
    }
    #[cfg(target_os = "windows")]
    {
        windows::name()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        std::env::consts::OS.to_string()
    }
}

/// The name of a Windows by its version: 10.0 is the number of both Windows 10 and Windows 11
/// (<https://learn.microsoft.com/en-us/windows/win32/sysinfo/operating-system-version>), told
/// apart by the build, 22000 the first of Windows 11
/// (<https://learn.microsoft.com/en-us/windows/release-health/windows11-release-information>).
#[cfg(any(target_os = "windows", test))]
fn windows_name(major: u32, minor: u32, build: u32) -> String {
    match (major, build) {
        (10, 22_000..) => format!("Windows 11 ({build})"),
        (10, _) => format!("Windows 10 ({build})"),
        _ => format!("Windows {major}.{minor} ({build})"),
    }
}

/// The version of the system `name` ([`name`]) as numbers with dots, for the least version an
/// update names; `None` where there is no such version (a Linux).
pub(crate) fn numbers(name: &str) -> Option<String> {
    if let Some(version) = name.strip_prefix("macOS ") {
        return Some(version.to_string());
    }
    // `windows_name`'s build: the major and the minor number of Windows 10 and 11 are 10.0.
    let (_, build) = name.strip_prefix("Windows 1")?.split_once('(')?;
    Some(format!("10.0.{}", build.strip_suffix(')')?))
}

/// The time `at`, in seconds since 1970, on the clock of the person's place:
/// `2026-12-22T10:42`. From the system's own `date` where the standard library knows no place.
#[cfg(unix)]
pub(crate) fn clock(at: u64) -> Option<String> {
    let mut date = std::process::Command::new("date");
    // POSIX `date` reads no given time: BSD's takes it by `-r`
    // (<https://man.freebsd.org/cgi/man.cgi?date>), GNU's by `-d @`
    // (<https://www.gnu.org/software/coreutils/manual/html_node/Seconds-since-the-Epoch.html>).
    if cfg!(target_os = "macos") {
        date.args(["-r", &at.to_string()]);
    } else {
        date.args(["-d", &format!("@{at}")]);
    }
    let said = date.arg("+%Y-%m-%dT%H:%M").output().ok()?;
    let said = String::from_utf8(said.stdout).ok()?;
    let said = said.trim();
    (said.len() == 16).then(|| said.to_string())
}

#[cfg(target_os = "windows")]
pub(crate) fn clock(at: u64) -> Option<String> {
    windows::clock(at)
}

/// `PRETTY_NAME` of an os-release text, its quotes and backslashes taken off; `None` when it is
/// not there or empty (os-release(5),
/// <https://www.freedesktop.org/software/systemd/man/latest/os-release.html>).
#[cfg(any(target_os = "linux", test))]
fn pretty_name(text: &str) -> Option<String> {
    let value = (text.lines())
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?
        .trim();
    let value = (['"', '\''].iter())
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value);
    let mut name = String::new();
    let mut letters = value.chars();
    while let Some(letter) = letters.next() {
        name.extend(if letter == '\\' {
            letters.next()
        } else {
            Some(letter)
        });
    }
    (!name.is_empty()).then_some(name)
}

/// The name of the Linux whose root folder is `root`, `/` for the running one: `PRETTY_NAME` of
/// `etc/os-release`, of `usr/lib/os-release` only when that is missing, else `Linux`. In a
/// Flatpak (`.flatpak-info` is there) both are the runtime's, so the person's system comes
/// first: `PRETTY_NAME` of `run/host/os-release` with ` (Flatpak)` after it (`flatpak run`,
/// <https://docs.flatpak.org/en/latest/flatpak-command-reference.html#flatpak-run>). Other
/// containers have `run/host` too, so it is read in a Flatpak alone.
#[cfg(any(target_os = "linux", test))]
fn linux_name(root: &std::path::Path) -> String {
    let named = |file: &str| {
        let text = std::fs::read_to_string(root.join(file)).ok()?;
        pretty_name(&text)
    };
    if root.join(".flatpak-info").exists()
        && let Some(host) = named("run/host/os-release")
    {
        return format!("{host} (Flatpak)");
    }
    let text = std::fs::read_to_string(root.join("etc/os-release")).or_else(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            std::fs::read_to_string(root.join("usr/lib/os-release"))
        } else {
            Err(error)
        }
    });
    (text.ok())
        .and_then(|text| pretty_name(&text))
        .unwrap_or_else(|| "Linux".to_string())
}

/// The calling thread's priority class by its name; macOS alone.
pub(crate) fn thread_class() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        macos::thread_class()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The process's resident memory in bytes.
pub(crate) fn resident_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        macos::resident_bytes()
    }
    #[cfg(target_os = "linux")]
    {
        linux::resident_bytes()
    }
    #[cfg(target_os = "windows")]
    {
        windows::resident_bytes()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}



#[cfg(test)]
pub(crate) fn private_bytes() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        windows::private_bytes()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// The resident bytes of a `/proc/<pid>/statm` text: its second field, in pages, times the page
/// size (proc_pid_statm(5), <https://man7.org/linux/man-pages/man5/proc_pid_statm.5.html>:
/// "resident ... (same as VmRSS in /proc/pid/status)", measured in pages).
#[cfg(any(target_os = "linux", test))]
pub(crate) fn statm_resident(text: &str, page: u64) -> Option<u64> {
    let pages: u64 = text.split_ascii_whitespace().nth(1)?.parse().ok()?;
    pages.checked_mul(page)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_int, c_uint, c_void};

    use objc2_foundation::NSProcessInfo;

    /// The version by `operatingSystemVersion`, its patch only when it is not 0.
    pub(super) fn name() -> String {
        let version = NSProcessInfo::processInfo().operatingSystemVersion();
        let (major, minor) = (version.majorVersion, version.minorVersion);
        match version.patchVersion {
            0 => format!("macOS {major}.{minor}"),
            patch => format!("macOS {major}.{minor}.{patch}"),
        }
    }

    /// `qos_class_t`'s values (the macOS SDK's `sys/qos.h`; Apple's "Energy Efficiency Guide",
    /// "Prioritize Work with Quality of Service Classes",
    /// <https://developer.apple.com/library/archive/documentation/Performance/Conceptual/EnergyGuide-iOS/PrioritizeWorkWithQoS.html>).
    const CLASSES: [(c_uint, &str); 6] = [
        (0x21, "user-interactive"),
        (0x19, "user-initiated"),
        (0x15, "default"),
        (0x11, "utility"),
        (0x09, "background"),
        (0x00, "unspecified"),
    ];

    /// `MACH_TASK_BASIC_INFO` and its record (the macOS SDK's `mach/task_info.h`).
    const MACH_TASK_BASIC_INFO: c_uint = 20;

    #[repr(C)]
    #[derive(Default)]
    struct MachTaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [c_int; 2],
        system_time: [c_int; 2],
        policy: c_int,
        suspend_count: c_int,
    }

    // The declarations of `pthread/pthread.h`, `pthread/qos.h`, `mach/mach_init.h` and
    // `mach/task.h` in the macOS SDK.
    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn pthread_self() -> *mut c_void;
        fn pthread_get_qos_class_np(
            thread: *mut c_void,
            class: *mut c_uint,
            relative: *mut c_int,
        ) -> c_int;
        static mach_task_self_: c_uint;
        fn task_info(task: c_uint, flavor: c_uint, out: *mut c_int, count: *mut c_uint) -> c_int;
    }

    pub(super) fn thread_class() -> Option<&'static str> {
        let mut class: c_uint = 0;
        let mut relative: c_int = 0;
        // SAFETY: `pthread_self` returns the calling thread, valid for this call; the two
        // pointers are to locals of the types `pthread_get_qos_class_np` writes (`pthread/qos.h`).
        #[allow(unsafe_code)]
        let read =
            unsafe { pthread_get_qos_class_np(pthread_self(), &raw mut class, &raw mut relative) };
        if read != 0 {
            return None;
        }
        CLASSES
            .iter()
            .find(|(value, _)| *value == class)
            .map(|(_, name)| *name)
    }

    pub(super) fn resident_bytes() -> Option<u64> {
        let mut info = MachTaskBasicInfo::default();
        let mut count = (size_of::<MachTaskBasicInfo>() / size_of::<c_uint>()) as c_uint;
        // SAFETY: `mach_task_self_` is the process's own task port, set before `main`; the record
        // and its count in 32-bit words are `MACH_TASK_BASIC_INFO`'s (`mach/task_info.h`), so
        // the call writes within it.
        #[allow(unsafe_code)]
        let read = unsafe {
            task_info(
                mach_task_self_,
                MACH_TASK_BASIC_INFO,
                (&raw mut info).cast::<c_int>(),
                &raw mut count,
            )
        };
        (read == 0).then_some(info.resident_size)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::c_int;

    #[allow(unsafe_code)]
    unsafe extern "C" {
        /// getpagesize(2), <https://man7.org/linux/man-pages/man2/getpagesize.2.html>.
        fn getpagesize() -> c_int;
    }

    /// The running system's name ([`super::linux_name`]).
    pub(super) fn name() -> String {
        super::linux_name(std::path::Path::new("/"))
    }

    pub(super) fn resident_bytes() -> Option<u64> {
        // SAFETY: a call with no arguments that reads the system's page size.
        #[allow(unsafe_code)]
        let page = unsafe { getpagesize() };
        let text = std::fs::read_to_string("/proc/self/statm").ok()?;
        super::statm_resident(&text, u64::try_from(page).ok()?)
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    #[cfg(test)]
    use windows_sys::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// The version by `RtlGetVersion`
    /// (<https://learn.microsoft.com/en-us/windows/win32/devnotes/rtlgetversion>).
    pub(super) fn name() -> String {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..OSVERSIONINFOW::default()
        };
        // SAFETY: the record is the function's own type with its size in `dwOSVersionInfoSize`,
        // so the call writes within it.
        #[allow(unsafe_code)]
        let read = unsafe { RtlGetVersion(&raw mut version) };
        if read != 0 {
            return "Windows".to_string();
        }
        super::windows_name(
            version.dwMajorVersion,
            version.dwMinorVersion,
            version.dwBuildNumber,
        )
    }

    /// The local time of `at` (SystemTimeToTzSpecificLocalTime with no zone given: the current
    /// one, <https://learn.microsoft.com/en-us/windows/win32/api/timezoneapi/nf-timezoneapi-systemtimetotzspecificlocaltime>).
    pub(super) fn clock(at: u64) -> Option<String> {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        // A FILETIME counts 100 ns from 1601
        // (<https://learn.microsoft.com/en-us/windows/win32/api/minwinbase/ns-minwinbase-filetime>).
        let ticks = at.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
        let file = FILETIME {
            dwLowDateTime: (ticks & 0xffff_ffff) as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: three records of the functions' own types, alive over both calls; a null zone is
        // the current one.
        #[allow(unsafe_code)]
        let read = unsafe {
            FileTimeToSystemTime(&raw const file, &raw mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local)
                    != 0
        };
        read.then(|| {
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}",
                local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
            )
        })
    }

    /// The working set (GetProcessMemoryInfo,
    /// <https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo>).
    pub(super) fn resident_bytes() -> Option<u64> {
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..PROCESS_MEMORY_COUNTERS::default()
        };
        // SAFETY: the process's pseudo handle, valid for the call and needing no close; the
        // record is the function's own type with its size in `cb`.
        #[allow(unsafe_code)]
        let read = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
        (read != 0).then(|| u64::try_from(counters.WorkingSetSize).ok())?
    }

    /// The commit charge, `PrivateUsage` (PROCESS_MEMORY_COUNTERS_EX,
    /// <https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex>).
    #[cfg(test)]
    pub(super) fn private_bytes() -> Option<u64> {
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size,
            ..PROCESS_MEMORY_COUNTERS_EX::default()
        };
        // SAFETY: as `resident_bytes`; the function takes the longer record through a pointer to
        // the shorter one, told apart by the size in `cb`.
        #[allow(unsafe_code)]
        let read = unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        (read != 0).then(|| u64::try_from(counters.PrivateUsage).ok())?
    }
}

#[cfg(test)]
mod tests {
    use super::{
        linux_name, name, numbers, pretty_name, resident_bytes, statm_resident, thread_class,
        windows_name,
    };

    /// on made root folders, a Flatpak is named by its host's os-release; without that
    /// file or a name in it, by the runtime's; outside a Flatpak the host's file is not read;
    /// no os-release at all is the bare `Linux`. The Flatpak's name gives no version numbers.
    #[test]
    fn the_name_of_a_linux_in_a_flatpak_and_outside() {
        let folder =
            std::env::temp_dir().join(format!("ifpdf-view-linux-name-{}", std::process::id()));
        let root = |case: &str, files: &[(&str, &str)]| {
            let root = folder.join(case);
            std::fs::create_dir_all(&root).expect("the case's folder is made");
            for (file, text) in files {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().expect("a file is in a folder"))
                    .expect("the file's folder is made");
                std::fs::write(path, text).expect("the file is written");
            }
            linux_name(&root)
        };
        let info = (".flatpak-info", "[Application]\n");
        let own = ("etc/os-release", "PRETTY_NAME=\"Runtime 1\"\n");
        let host = ("run/host/os-release", "PRETTY_NAME=\"Host 2.3 LTS\"\n");

        let flatpak = root("flatpak", &[info, own, host]);
        assert_eq!(flatpak, "Host 2.3 LTS (Flatpak)");
        assert_eq!(numbers(&flatpak), None);
        assert_eq!(root("no-host-file", &[info, own]), "Runtime 1");
        let nameless = ("run/host/os-release", "ID=host\n");
        assert_eq!(root("no-host-name", &[info, own, nameless]), "Runtime 1");
        assert_eq!(root("not-a-flatpak", &[own, host]), "Runtime 1");
        let vendor = ("usr/lib/os-release", own.1);
        assert_eq!(root("usr-lib", &[vendor]), "Runtime 1");
        assert_eq!(root("no-os-release", &[]), "Linux");
        std::fs::remove_dir_all(&folder).expect("the test's folder is removed");
    }

    /// the resident memory lies between 0 and the machine's memory; on macOS the calling
    /// thread's class is a named class, not unspecified (a thread the system starts has one);
    /// the Linux parser gives pages times the page size. the system's name has its
    /// version; build 22000 of Windows 10.0 is Windows 11, an older one Windows 10; the name of
    /// an os-release text with its quotes and backslashes off, none when it has none.
    #[test]
    fn the_system_readers() {
        if cfg!(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )) {
            let resident = resident_bytes().expect("the resident memory is read");
            let memory = ifpdf_host::physical_memory().expect("the machine's memory is read");
            assert!(
                resident > 0 && resident < memory,
                "resident {resident} of {memory}"
            );
        }
        if cfg!(target_os = "macos") {
            let class = thread_class().expect("the thread's class is read");
            assert_ne!(class, "unspecified");
        } else {
            assert_eq!(thread_class(), None);
        }
        // statm: size resident shared text lib data dt, in pages.
        assert_eq!(
            statm_resident("90000 1234 300 50 0 7000 0\n", 16_384),
            Some(1234 * 16_384)
        );
        assert_eq!(statm_resident("90000", 4096), None);
        let name = name();
        println!("the system: {name}");
        let start = match std::env::consts::OS {
            "macos" => "macOS ",
            "windows" => "Windows 1",
            _ => "Linux",
        };
        if start == "Linux" {
            assert_ne!(name, start, "the bare name");
        } else {
            assert!(
                name.starts_with(start) && name.len() > start.len(),
                "{name}"
            );
        }
        assert_eq!(windows_name(10, 0, 22_000), "Windows 11 (22000)");
        assert_eq!(windows_name(10, 0, 19_045), "Windows 10 (19045)");
        assert_eq!(windows_name(6, 3, 9_600), "Windows 6.3 (9600)");
        let text = "NAME=\"Some\"\nPRETTY_NAME=\"Some \\\"Great\\\" Linux 12\"\nID=some\n";
        assert_eq!(
            pretty_name(text).as_deref(),
            Some("Some \"Great\" Linux 12")
        );
        assert_eq!(pretty_name("NAME=Some\nID=some\n"), None);
    }
}
