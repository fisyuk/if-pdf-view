//! The system's memory pressure: one thin adapter per system
//! turning its signal into a level, sent to the interface thread, which calls
//! `Session::on_pressure`. Each change of level is logged once and sent once.
//!
//! - macOS: a dispatch source of the memory-pressure type, its normal, warning and critical
//!   events (<https://developer.apple.com/documentation/dispatch/dispatch_source_type_memorypressure>).
//! - Windows: `CreateMemoryResourceNotification(LowMemoryResourceNotification)`, its state read
//!   once a second by `QueryMemoryResourceNotification`: signaled is critical, else normal
//!   (<https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-creatememoryresourcenotification>).
//! - Linux: `/proc/meminfo` read once a second, `MemAvailable` against `MemTotal`
//!   (<https://docs.kernel.org/filesystems/proc.html>, "meminfo").

use ifpdf_view_commands::Pressure;

/// What gets each new level.
type Report = Box<dyn Fn(Pressure) + Send + Sync>;

/// Starts the system's adapter: `send` gets each new level, on the adapter's thread.
pub(crate) fn start(send: Report) {
    #[cfg(target_os = "macos")]
    macos::start(send);
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    polled(send);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    drop(send);
}

/// Sends a level, and logs it, only when it differs from the last one.
struct Changes {
    last: Option<Pressure>,
    send: Report,
}

impl Changes {
    fn new(send: Report) -> Changes {
        Changes { last: None, send }
    }

    fn report(&mut self, level: Pressure) {
        if self.last != Some(level) {
            tracing::info!(?level, "the system's memory pressure");
            self.last = Some(level);
            (self.send)(level);
        }
    }
}

/// The level `/proc/meminfo`'s text gives: `MemAvailable` under 10 % of `MemTotal` is a
/// warning, under 5 % critical, else normal; `None` without either line. Both lines are in the
/// same unit (kB), so their ratio needs no conversion. The 10 % and 5 % are View's choice.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn meminfo_level(text: &str) -> Option<Pressure> {
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let value = line.strip_prefix(name)?.strip_prefix(':')?;
            value.split_whitespace().next()?.parse::<u64>().ok()
        })
    };
    let total = field("MemTotal")?;
    let available = field("MemAvailable")?;
    Some(if available.saturating_mul(20) < total {
        Pressure::Critical
    } else if available.saturating_mul(10) < total {
        Pressure::Warning
    } else {
        Pressure::Normal
    })
}

/// Reads the level once a second on a thread of its own (Windows, Linux).
#[cfg(any(target_os = "windows", target_os = "linux"))]
fn polled(send: Report) {
    let spawned = std::thread::Builder::new()
        .name("memory pressure".to_string())
        .spawn(move || {
            let mut changes = Changes::new(send);
            let mut read = reader();
            loop {
                let Some(level) = read() else {
                    tracing::info!("no memory pressure signal on this system");
                    return;
                };
                changes.report(level);
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
    if let Err(error) = spawned {
        tracing::info!(%error, "no memory pressure thread");
    }
}

/// Linux's reading: `/proc/meminfo`.
#[cfg(target_os = "linux")]
fn reader() -> impl FnMut() -> Option<Pressure> {
    || {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        meminfo_level(&text)
    }
}

/// Windows' reading: the low-memory resource notification's state.
#[cfg(target_os = "windows")]
fn reader() -> impl FnMut() -> Option<Pressure> {
    use windows_sys::Win32::System::Memory::{
        CreateMemoryResourceNotification, LowMemoryResourceNotification,
        QueryMemoryResourceNotification,
    };
    // SAFETY: a plain call with a valid notification type; a null handle is checked below.
    #[allow(unsafe_code)]
    let handle = unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) };
    move || {
        if handle.is_null() {
            return None;
        }
        let mut state = 0;
        // SAFETY: the handle is the notification made above, open for the thread's life; the
        // state is a valid `BOOL` to write.
        #[allow(unsafe_code)]
        let read = unsafe { QueryMemoryResourceNotification(handle, &raw mut state) };
        if read == 0 {
            return None;
        }
        Some(if state != 0 {
            Pressure::Critical
        } else {
            Pressure::Normal
        })
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use dispatch2::{
        _dispatch_source_type_memorypressure, DispatchObject, DispatchRetained, DispatchSource,
    };
    use ifpdf_view_commands::Pressure;

    use super::{Changes, Report};

    /// The memory-pressure source's event flags (`DISPATCH_MEMORYPRESSURE_NORMAL`, `_WARN`,
    /// `_CRITICAL`; <https://developer.apple.com/documentation/dispatch/dispatch_source_memorypressure_flags_t>).
    const NORMAL: usize = 0x1;
    const WARN: usize = 0x2;
    const CRITICAL: usize = 0x4;

    /// The source and what its events go to; leaked, so it lives as long as the process.
    struct Adapter {
        source: DispatchRetained<DispatchSource>,
        changes: Mutex<Changes>,
    }

    pub(super) fn start(send: Report) {
        // SAFETY: the system's memory-pressure source type, handle 0 and a mask of that type's
        // flags, as `dispatch_source_create` documents for it; no queue: the default global one.
        #[allow(unsafe_code)]
        let source = unsafe {
            DispatchSource::new(
                (&raw const _dispatch_source_type_memorypressure).cast_mut(),
                0,
                NORMAL | WARN | CRITICAL,
                None,
            )
        };
        let adapter: &'static Adapter = Box::leak(Box::new(Adapter {
            source: source.retain(),
            changes: Mutex::new(Changes::new(send)),
        }));
        // SAFETY: the context is the leaked adapter, valid for the process's life, set before
        // the handler and the activation.
        #[allow(unsafe_code)]
        unsafe {
            source.set_context(std::ptr::from_ref(adapter).cast_mut().cast::<c_void>());
        }
        source.set_event_handler_f(event);
        source.activate();
    }

    /// The source's event: its flags to a level.
    extern "C" fn event(context: *mut c_void) {
        // SAFETY: the context is the leaked `Adapter` `start` set, valid for the process's life.
        #[allow(unsafe_code)]
        let adapter = unsafe { &*context.cast::<Adapter>() };
        let flags = adapter.source.data();
        let level = if flags & CRITICAL != 0 {
            Pressure::Critical
        } else if flags & WARN != 0 {
            Pressure::Warning
        } else {
            Pressure::Normal
        };
        if let Ok(mut changes) = adapter.changes.lock() {
            changes.report(level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/proc/meminfo`'s level, by `MemAvailable` against `MemTotal` (16 GiB),
    /// never by `MemFree` (100 MiB, under 5 % whatever is available).
    #[test]
    fn the_linux_reading() {
        let text = |available: Option<u64>| {
            let mut text =
                String::from("MemTotal:       16777216 kB\nMemFree:          102400 kB\n");
            if let Some(kb) = available {
                text += &format!("MemAvailable:   {kb} kB\n");
            }
            text += "Buffers:          204800 kB\n";
            text
        };
        let gib = |tenths: u64| tenths * 1024 * 1024 / 10;
        assert_eq!(
            meminfo_level(&text(Some(gib(80)))),
            Some(Pressure::Normal),
            "8 GiB"
        );
        assert_eq!(
            meminfo_level(&text(Some(gib(12)))),
            Some(Pressure::Warning),
            "1.2 GiB"
        );
        assert_eq!(
            meminfo_level(&text(Some(gib(5)))),
            Some(Pressure::Critical),
            "0.5 GiB"
        );
        assert_eq!(meminfo_level(&text(None)), None, "no MemAvailable line");
    }
}
