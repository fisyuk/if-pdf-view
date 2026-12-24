//! The interface thread's priority on Windows. Every thread starts at
//! `THREAD_PRIORITY_NORMAL`, and Microsoft's scheduling guide advises
//! `THREAD_PRIORITY_ABOVE_NORMAL` or `THREAD_PRIORITY_HIGHEST` for a process's input thread
//! ("Scheduling Priorities",
//! <https://learn.microsoft.com/en-us/windows/win32/procthread/scheduling-priorities>). The
//! thread that runs the event loop takes the lower of the two at the start; View's work threads
//! and the engine's stay at the normal level. The interface thread never waits for a worker (a
//! stop only sets flags), so the raise takes from the work only its own short bursts.

/// Raises the calling thread to `THREAD_PRIORITY_ABOVE_NORMAL`. A refusal by the system is
/// logged, and the start goes on at the normal level.
pub(crate) fn raise_interface_thread() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // SAFETY: `GetCurrentThread` returns the calling thread's pseudo handle, valid for this call
    // and needing no close; the priority is one of the documented levels.
    #[allow(unsafe_code)]
    let raised = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    if raised == 0 {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "the interface thread keeps the normal priority"
        );
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    };

    use super::raise_interface_thread;

    /// The calling thread's priority level.
    #[allow(unsafe_code)]
    fn priority() -> i32 {
        // SAFETY: a read of the calling thread's level through its pseudo handle.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    /// the raise. Defects: a wrong constant, or a raise of another thread or handle; no Mac
    /// test compiles it.
    #[test]
    fn the_raise_lifts_the_calling_thread_alone() {
        let raised = std::thread::spawn(|| {
            raise_interface_thread();
            priority()
        })
        .join()
        .expect("the raising thread ends");
        assert_eq!(raised, THREAD_PRIORITY_ABOVE_NORMAL, "the raised thread");
        assert_eq!(priority(), THREAD_PRIORITY_NORMAL, "the spawning thread");
    }
}
