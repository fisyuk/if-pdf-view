//! Explicit allocator collection: calls mimalloc's
//! `mi_collect` on the calling thread to drain its free lists and, but on the interface thread,
//! to purge empty arena chunks back to the OS.

use std::cell::Cell;

// Keep `libmimalloc-sys` linked into `ifpdf-view`'s library and unit-test targets under Rust 2024
// regardless of whether the final binary installs `mimalloc::MiMalloc` as `#[global_allocator]`.
use mimalloc as _;

// SAFETY: `libmimalloc-sys` (`build.rs`, `c_src/mimalloc/v3/include/mimalloc.h:101-103, 189`)
// unconditionally compiles and exports `void mi_collect(bool force)` with C linkage on macOS,
// Windows MSVC, and Linux.
#[allow(unsafe_code)]
unsafe extern "C" {
    fn mi_collect(force: bool);
}

thread_local! {
    /// Whether this is the interface thread ([`spare_this_thread`]).
    static SPARED: Cell<bool> = const { Cell::new(false) };
}

/// Names the calling thread the interface's: [`collect`] never forces the purge on it from now
/// on. A forced purge goes over every arena of the process (`mi_theap_collect_ex`,
/// `c_src/mimalloc/v3/src/theap.c`), and the window would wait for it.
pub(crate) fn spare_this_thread() {
    SPARED.set(true);
}

/// Collects the calling thread's mimalloc heap and force-purges emptied arena chunks back to the
/// OS (`MADV_FREE_REUSABLE` on macOS, `MADV_DONTNEED` on Linux, `VirtualFree(MEM_DECOMMIT)` on
/// Windows). On the interface thread ([`spare_this_thread`]) the collect is not forced: the
/// chunks it empties are left to the next purge, another thread's or the allocator's own.
pub(crate) fn collect() {
    let force = !SPARED.get();
    // SAFETY: `mi_collect` takes a plain C `bool`, operates safely on the calling thread's
    // mimalloc heap (even if no mimalloc allocations occurred on this thread), and has no
    // preconditions beyond the C runtime being initialized.
    #[allow(unsafe_code)]
    unsafe {
        mi_collect(force);
    }
}

#[cfg(test)]
mod tests {
    use super::collect;

    /// `mi_collect` links cleanly and is safe to invoke on both the main thread and
    /// spawned worker threads.
    #[test]
    fn reclaim_collect_is_safe_across_threads() {
        let mut buf = vec![1u8; 64 * 1024];
        buf[0] = 2;
        drop(buf);
        collect();

        let worker = std::thread::spawn(|| {
            let mut other = vec![3u8; 64 * 1024];
            other[0] = 4;
            drop(other);
            collect();
        });
        worker.join().expect("worker thread should exit cleanly");
        collect();
    }
}
