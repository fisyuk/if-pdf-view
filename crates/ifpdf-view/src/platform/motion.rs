//! Whether the system asks for less motion.
//! Where it gives no answer, motion is
//! not reduced.

/// The system's word, asked at each click; a line of the log says it.
pub(crate) fn asked() -> impl Fn() -> bool + Send + Sync + 'static {
    let reduced = system();
    move || {
        let reduced = reduced();
        tracing::info!("reduced motion {reduced}");
        reduced
    }
}

/// macOS: "Reduce motion" of the accessibility settings.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn system() -> impl Fn() -> bool + Send + Sync + 'static {
    use objc2_app_kit::NSWorkspace;

    // SAFETY: a plain property of the shared workspace, which lives as long as the program.
    || unsafe { NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() }
}

/// Windows: the animations of a window's content turned off.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn system() -> impl Fn() -> bool + Send + Sync + 'static {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    || {
        let mut animated: windows_sys::core::BOOL = 1;
        // SAFETY: the action writes one BOOL to the address given, which lives through the call.
        let given = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                std::ptr::from_mut(&mut animated).cast(),
                0,
            )
        };
        given != 0 && animated == 0
    }
}

/// Linux: the portal's `reduced-motion`. A call to it may wait, so a thread of its own makes it, at
/// the start and at each click, one at a time; a click goes by the last answer.
#[cfg(target_os = "linux")]
fn system() -> impl Fn() -> bool + Send + Sync + 'static {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let (last, asking) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let ask = {
        let last = Arc::clone(&last);
        move || {
            if asking.swap(true, Ordering::AcqRel) {
                return;
            }
            let (last, done) = (Arc::clone(&last), Arc::clone(&asking));
            let asked = std::thread::Builder::new()
                .name("reduced motion".into())
                .spawn(move || {
                    last.store(portal() == Some(1), Ordering::Release);
                    done.store(false, Ordering::Release);
                });
            if asked.is_err() {
                asking.store(false, Ordering::Release);
            }
        }
    };
    ask();
    move || {
        let reduced = last.load(Ordering::Acquire);
        ask();
        reduced
    }
}

/// What the portal answers of `reduced-motion`; `None` for an error or another type.
#[cfg(target_os = "linux")]
fn portal() -> Option<u32> {
    use zbus::zvariant::{OwnedValue, Value};

    let connection = zbus::blocking::Connection::session().ok()?;
    let answer = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "reduced-motion"),
        )
        .ok()?;
    let value: OwnedValue = answer.body().deserialize().ok()?;
    match &*value {
        Value::U32(value) => Some(*value),
        _ => None,
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system() -> impl Fn() -> bool + Send + Sync + 'static {
    || false
}
