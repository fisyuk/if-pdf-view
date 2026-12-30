//! Windows: who converts to a display.

use super::Converts;

/// `DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`, the space of a display in HDR
/// (<https://learn.microsoft.com/en-us/windows/win32/api/dxgicommon/ne-dxgicommon-dxgi_color_space_type>).
const PQ: i32 = 12;

/// The first build with automatic color management, whose displays DXGI reports as sRGB
/// (<https://learn.microsoft.com/en-us/windows/win32/direct3darticles/high-dynamic-range>).
const MANAGES: u32 = 22621;

/// What the system answered of a display.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Answer {
    /// The session is one of Remote Desktop.
    pub(super) remote: bool,
    /// The system's build.
    pub(super) build: u32,
    /// The color space of the display's output; none where the question failed.
    pub(super) space: Option<i32>,
    /// The call for the display's default profile gave one; none where the question failed.
    pub(super) given: Option<bool>,
}

/// Who converts. While the system does, the call for the default profile gives none
/// (<https://learn.microsoft.com/en-us/windows/win32/wcs/advanced-color-icc-profiles>), so from
/// [`MANAGES`] on none given may mean either, and is not `Nobody`.
pub(super) fn choice(answer: Answer) -> Converts {
    match (answer.space, answer.given) {
        _ if answer.remote => Converts::Unknown,
        (None, _) => Converts::Unknown,
        (Some(PQ), _) => Converts::System { hdr: true },
        (Some(_), Some(given)) if answer.build < MANAGES || given => Converts::Nobody,
        (Some(_), _) => Converts::Unknown,
    }
}

#[cfg(target_os = "windows")]
pub(crate) use system::follow;
#[cfg(target_os = "windows")]
pub(super) use system::watch;

/// The questions to the system and what tells of a change.
///
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod system {
    use std::path::Path;
    use std::ptr;
    use std::sync::OnceLock;

    use ::windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
    use ::windows::core::Interface as _;
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::Devices::Display::DISPLAYCONFIG_PATH_INFO;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND, LUID, LocalFree,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, EnumDisplayDevicesW,
    };
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, OPEN_EXISTING};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
        REG_NOTIFY_CHANGE_NAME, RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW,
    };
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    use windows_sys::Win32::System::Threading::{
        CreateEventW, INFINITE, ResetEvent, WaitForMultipleObjects,
    };
    use windows_sys::Win32::UI::ColorSystem::{
        COLORPROFILESUBTYPE, COLORPROFILETYPE, CPST_NONE, CPST_STANDARD_DISPLAY_COLOR_MODE,
        CPT_ICC, CloseColorProfile, GetColorProfileFromHandle, OpenColorProfileW, PROFILE,
        PROFILE_FILENAME, PROFILE_READ, WCS_PROFILE_MANAGEMENT_SCOPE,
        WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER, WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE,
        WcsGetDefaultColorProfile, WcsGetDefaultColorProfileSize, WcsGetUsePerUserProfiles,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_REMOTESESSION, WM_DISPLAYCHANGE, WM_NCDESTROY,
    };
    use windows_sys::core::{HRESULT, PWSTR, s, w};

    use super::super::{EVERY, MOST, Reader, ScreenColor, profile};
    use super::{Answer, Converts, choice};
    use crate::platform::display::windows::{paths, text};

    /// The two keys whose change tells of another profile: the person's and the system's
    /// (<https://learn.microsoft.com/en-us/windows/win32/wcs/wcs-registry-keys>). Only watched.
    const KEYS: [(HKEY, &str); 2] = [
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ICM\ProfileAssociations\Display\{4d36e96e-e325-11ce-bfc1-08002be10318}",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e96e-e325-11ce-bfc1-08002be10318}",
        ),
    ];

    /// `CLASS_MONITOR` of `Icm.h`, the class `mntr`.
    const MONITOR: u32 = 0x6D6E_7472;

    /// The program's reader, for the windows' messages.
    static READER: OnceLock<Reader> = OnceLock::new();

    /// Asks `reader` for a look at a change of the two keys, on a thread of its own, and at a change of
    /// the displays, told to the windows ([`follow`]). What answers a look is returned.
    pub(crate) fn watch(reader: &Reader) -> impl FnMut(&str) -> Vec<ScreenColor> + Send + use<> {
        let own = READER.get_or_init(|| reader.clone()).clone();
        let spawned = std::thread::Builder::new()
            .name("display color keys".to_string())
            .spawn(move || watch_keys(&own));
        if let Err(error) = spawned {
            tracing::info!(%error, "no thread for the changes of the displays' profiles");
        }
        ask
    }

    fn ask(language: &str) -> Vec<ScreenColor> {
        // SAFETY: a number of the system, no pointer.
        let remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
        let displays = if remote { Vec::new() } else { displays() };
        if displays.is_empty() {
            let answer = Answer {
                remote,
                ..Answer::default()
            };
            return vec![ScreenColor::new(EVERY.to_string(), choice(answer), None)];
        }
        let (build, spaces, paths) = (build(), spaces(), paths());
        let read = |gdi: String| {
            // The first of the displays that show one picture.
            let path = paths.iter().find(|(name, _)| *name == gdi);
            let file = default(&gdi, path.map(|(_, path)| path));
            let space = spaces.iter().find(|(name, _)| *name == gdi);
            let converts = choice(Answer {
                remote,
                build,
                space: space.map(|(_, space)| *space),
                given: file.as_ref().ok().map(Option::is_some),
            });
            let profile = match file {
                Ok(Some(file)) if converts == Converts::Nobody => {
                    Some(bytes(&file).and_then(|bytes| {
                        let stem = Path::new(&file)
                            .file_stem()
                            .map(|stem| stem.to_string_lossy());
                        // No field and no call says where a profile came from: never `made`.
                        profile(bytes, language, stem.as_deref(), false)
                    }))
                }
                Ok(_) => None,
                Err(why) => Some(Err(why)),
            };
            ScreenColor::new(gdi, converts, profile)
        };
        displays.into_iter().map(read).collect()
    }

    /// `text` as the system's calls take it.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The devices `EnumDisplayDevicesW` lists under `of`, the desktop's displays where it is none, that
    /// are in use.
    fn devices(of: Option<&str>) -> impl Iterator<Item = DISPLAY_DEVICEW> {
        // Of a monitor the same bit is `DISPLAY_DEVICE_ACTIVE`.
        const USED: u32 = DISPLAY_DEVICE_ATTACHED_TO_DESKTOP;
        let of = of.map(wide);
        let device = move |n| {
            let mut device = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..DISPLAY_DEVICEW::default()
            };
            let of = of.as_ref().map_or(ptr::null(), |of| of.as_ptr());
            // SAFETY: a string with a zero at its end or null, and a local that states its size.
            (unsafe { EnumDisplayDevicesW(of, n, &raw mut device, 0) } != 0).then_some(device)
        };
        (0..)
            .map_while(device)
            .filter(|device| device.StateFlags & USED != 0)
    }

    /// The names of the desktop's displays, as winit gives them.
    fn displays() -> Vec<String> {
        devices(None)
            .map(|device| text(&device.DeviceName))
            .collect()
    }

    /// The system's build; the newest where it is not told, which claims the least.
    fn build() -> u32 {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..OSVERSIONINFOW::default()
        };
        // SAFETY: a local that states its size.
        match unsafe { RtlGetVersion(&raw mut version) } {
            0 => version.dwBuildNumber,
            _ => u32::MAX,
        }
    }

    /// The color space of each display's output. A factory tells the state at its making, so it is
    /// a new one each time
    /// (<https://learn.microsoft.com/en-us/windows/win32/direct3darticles/high-dynamic-range>).
    fn spaces() -> Vec<(String, i32)> {
        let mut spaces = Vec::new();
        // SAFETY: calls of the bindings alone, which own what they give; the description is a value.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return spaces;
            };
            for adapter in (0..).map_while(|n| factory.EnumAdapters1(n).ok()) {
                for output in (0..).map_while(|n| adapter.EnumOutputs(n).ok()) {
                    let told = output.cast::<IDXGIOutput6>();
                    if let Ok(told) = told.and_then(|output| output.GetDesc1()) {
                        spaces.push((text(&told.DeviceName), told.ColorSpace.0));
                    }
                }
            }
        }
        spaces
    }

    /// The types of `ColorProfileGetDisplayUserScope` and `ColorProfileGetDisplayDefault`.
    type ScopeOf =
        unsafe extern "system" fn(LUID, u32, *mut WCS_PROFILE_MANAGEMENT_SCOPE) -> HRESULT;
    type DefaultOf = unsafe extern "system" fn(
        WCS_PROFILE_MANAGEMENT_SCOPE,
        LUID,
        u32,
        COLORPROFILETYPE,
        COLORPROFILESUBTYPE,
        *mut PWSTR,
    ) -> HRESULT;

    /// The two calls, looked up as the program runs: a Windows without them would not start a program
    /// that imports them.
    fn calls() -> Option<(ScopeOf, DefaultOf)> {
        static CALLS: OnceLock<Option<(ScopeOf, DefaultOf)>> = OnceLock::new();
        *CALLS.get_or_init(|| {
            // SAFETY: names with a zero at the end; the library stays loaded. The functions have the types
            // `windows-sys` declares for these names.
            unsafe {
                let flags = LOAD_LIBRARY_SEARCH_SYSTEM32;
                let library = LoadLibraryExW(w!("mscms.dll"), ptr::null_mut(), flags);
                if library.is_null() {
                    return None;
                }
                let scope = GetProcAddress(library, s!("ColorProfileGetDisplayUserScope"))?;
                let default = GetProcAddress(library, s!("ColorProfileGetDisplayDefault"))?;
                Some((
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, ScopeOf>(scope),
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, DefaultOf>(default),
                ))
            }
        })
    }

    /// The file of the default profile of the display `gdi`, none where it has none, or why the system
    /// did not say. The kind asked for is never the one of HDR: that one is answered while the system
    /// converts too.
    fn default(
        gdi: &str,
        path: Option<&DISPLAYCONFIG_PATH_INFO>,
    ) -> Result<Option<String>, &'static str> {
        const FAILED: &str = "the system did not say which it is";
        // `HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)`.
        const NONE: HRESULT = 0x8007_0002_u32 as HRESULT;
        let Some((scope_of, default_of)) = calls() else {
            return old_default(gdi).ok_or(FAILED);
        };
        // The calls take the target's adapter and the source's id
        // (<https://learn.microsoft.com/en-us/windows/win32/api/icm/nf-icm-colorprofilegetdisplaydefault>).
        let path = path.ok_or(FAILED)?;
        let (adapter, id) = (path.targetInfo.adapterId, path.sourceInfo.id);
        let mut scope = WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE;
        // SAFETY: a local of the type the call writes.
        if unsafe { scope_of(adapter, id, &raw mut scope) } != 0 {
            return Err(FAILED);
        }
        let mut name: PWSTR = ptr::null_mut();
        let kind = CPST_STANDARD_DISPLAY_COLOR_MODE;
        // SAFETY: as above.
        match unsafe { default_of(scope, adapter, id, CPT_ICC, kind, &raw mut name) } {
            0 if name.is_null() => Ok(None),
            0 => {
                // SAFETY: the call gave a string with a zero at its end, this one's to free, once.
                let file = unsafe {
                    let length = (0..).take_while(|n| *name.add(*n) != 0).count();
                    let file = String::from_utf16_lossy(std::slice::from_raw_parts(name, length));
                    LocalFree(name.cast());
                    file
                };
                Ok(Some(file).filter(|file| !file.is_empty()))
            }
            NONE => Ok(None),
            _ => Err(FAILED),
        }
    }

    /// The same by the calls of a Windows before the new ones, which take the monitor's id
    /// (`MONITOR\…\{…}\0002`) and not its name; the outer none where they fail.
    fn old_default(gdi: &str) -> Option<Option<String>> {
        // SAFETY: the last error of this thread.
        let failed = || match unsafe { GetLastError() } {
            ERROR_FILE_NOT_FOUND => Some(None),
            _ => None,
        };
        let monitor = wide(&text(&devices(Some(gdi)).next()?.DeviceID));
        let monitor = monitor.as_ptr();
        let mut own = 0;
        // SAFETY: a string with a zero at its end, and a local of the type the call writes.
        if unsafe { WcsGetUsePerUserProfiles(monitor, MONITOR, &raw mut own) } == 0 {
            return None;
        }
        let scope = match own {
            0 => WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE,
            _ => WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER,
        };
        let mut size = 0;
        // SAFETY: as above.
        let told = unsafe {
            WcsGetDefaultColorProfileSize(scope, monitor, CPT_ICC, CPST_NONE, 0, &raw mut size)
        };
        if told == 0 {
            return failed();
        }
        // The size is in bytes.
        let mut name = vec![0_u16; size as usize / 2 + 1];
        let at = name.as_mut_ptr();
        // SAFETY: as above, and room for the bytes stated.
        let told =
            unsafe { WcsGetDefaultColorProfile(scope, monitor, CPT_ICC, CPST_NONE, 0, size, at) };
        match told {
            0 => failed(),
            _ => Some(Some(text(&name)).filter(|name| !name.is_empty())),
        }
    }

    /// The bytes of the profile `file`, by the system's own reader, which knows the folder of a bare
    /// name.
    fn bytes(file: &str) -> Result<Vec<u8>, &'static str> {
        const UNREAD: &str = "its file cannot be read";
        let mut name = wide(file);
        let asked = PROFILE {
            dwType: PROFILE_FILENAME,
            pProfileData: name.as_mut_ptr().cast(),
            cbDataSize: size_of_val(name.as_slice()) as u32,
        };
        // SAFETY: the record points at a live string of the size it states.
        let open = unsafe {
            OpenColorProfileW(
                &raw const asked,
                PROFILE_READ,
                FILE_SHARE_READ,
                OPEN_EXISTING,
            )
        };
        if open == 0 {
            return Err(UNREAD);
        }
        let mut size = 0;
        // SAFETY: an open profile; without a buffer the call writes the size alone.
        unsafe { GetColorProfileFromHandle(open, ptr::null_mut(), &raw mut size) };
        // One byte over the bound is enough for the rules to refuse it.
        let mut bytes = vec![0; (size as usize).min(MOST + 1)];
        let read = bytes.len() == size as usize
            // SAFETY: an open profile, and room for the bytes stated.
            && unsafe { GetColorProfileFromHandle(open, bytes.as_mut_ptr(), &raw mut size) } != 0;
        // SAFETY: opened above and closed once.
        unsafe { CloseColorProfile(open) };
        match read || bytes.len() > MOST {
            true => Ok(bytes),
            false => Err(UNREAD),
        }
    }

    /// An open key of the registry.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: opened by `nearest` and closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// The key `path` of `root`, else its nearest parent that is there, open for its changes; the length
    /// of the path of the one it is.
    fn nearest(root: HKEY, path: &str) -> Option<(Key, usize)> {
        let mut at = path;
        loop {
            let mut key: HKEY = ptr::null_mut();
            // SAFETY: a key of the system's own, a string with a zero at its end, and a local of the type
            // the call writes.
            let error =
                unsafe { RegOpenKeyExW(root, wide(at).as_ptr(), 0, KEY_NOTIFY, &raw mut key) };
            if error == 0 {
                return Some((Key(key), at.len()));
            }
            at = &at[..at.rfind('\\')?];
        }
    }

    /// Has `event` set at the next change of the key `path` of `root` or below it, or, while it is not
    /// there, when its nearest parent gets a key. One change is told for one call.
    fn arm(root: HKEY, path: &str, event: HANDLE) -> Option<Key> {
        loop {
            // A key closed with its change not yet told sets the event too.
            // SAFETY: an event this thread made.
            unsafe { ResetEvent(event) };
            let (key, depth) = nearest(root, path)?;
            let whole = depth == path.len();
            let of = match whole {
                true => REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                false => REG_NOTIFY_CHANGE_NAME,
            };
            // SAFETY: an open key and an event, both living on; this thread waits for it.
            let error = unsafe { RegNotifyChangeKeyValue(key.0, i32::from(whole), of, event, 1) };
            if error != 0 {
                tracing::info!(error, "a change of the displays' profiles is not told");
                return None;
            }
            // Made since it was looked for: that change was before the call.
            if nearest(root, path)?.1 == depth {
                return Some(key);
            }
        }
    }

    /// Asks `reader` for a look at each change of [`KEYS`].
    fn watch_keys(reader: &Reader) {
        // SAFETY: events without a name, reset by the wait that they end.
        let events = KEYS.map(|_| unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) });
        let mut keys = [None, None];
        if events.iter().all(|event| !event.is_null()) {
            for ((key, event), (root, path)) in keys.iter_mut().zip(events).zip(KEYS) {
                *key = arm(root, path, event);
            }
        }
        while keys.iter().any(Option::is_some) {
            // SAFETY: as many events as stated, all of this thread.
            let set = unsafe {
                WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, INFINITE)
            } as usize;
            let (Some(key), Some(event), Some((root, path))) =
                (keys.get_mut(set), events.get(set), KEYS.get(set))
            else {
                break;
            };
            // Closed before the event is reset.
            *key = None;
            *key = arm(*root, path, *event);
            // After it is armed, so that no change falls between.
            reader.look();
        }
        drop(keys);
        for event in events.into_iter().filter(|event| !event.is_null()) {
            // SAFETY: made above and closed once, with no key left to set it.
            unsafe { CloseHandle(event) };
        }
        tracing::info!("another profile of a display is seen at the next focus alone");
    }

    /// Our subclass's id; `alt_hold` has one of its own.
    const SUBCLASS: usize = 2;

    /// Has the window `hwnd` tell of a change of the displays, until it is destroyed: the message is sent
    /// to every top-level window and not posted, so the toolkit's queue never has it
    /// (<https://learn.microsoft.com/en-us/windows/win32/gdi/wm-displaychange>). Every document
    /// window tells it, for any of them can be closed.
    pub(crate) fn follow(hwnd: isize) {
        // SAFETY: the live window's handle, whose thread this is; the procedure takes no data.
        if unsafe { SetWindowSubclass(hwnd as _, Some(tell), SUBCLASS, 0) } == 0 {
            tracing::info!("no subclass: a change of the displays is seen at the next focus");
        }
    }

    unsafe extern "system" fn tell(
        hwnd: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        _data: usize,
    ) -> isize {
        match message {
            WM_DISPLAYCHANGE => {
                if let Some(reader) = READER.get() {
                    reader.look();
                }
                // A driver that starts again changes them too.
                crate::renderer::ask_for_probe();
            }
            // SAFETY: the window's last message, on its own thread.
            WM_NCDESTROY => unsafe {
                RemoveWindowSubclass(hwnd, Some(tell), SUBCLASS);
            },
            _ => {}
        }
        // SAFETY: the arguments are the ones the system gave this subclass.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}
