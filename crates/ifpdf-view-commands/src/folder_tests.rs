//! The temporary folders of this test binary: each goes with its last handle, and what a killed run
//! left goes at the next one.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// A temporary folder of the test, removed when its last handle is dropped: a bench that
/// writes to a store in it holds one as its last field, so the folder outlives the store's
/// writer whatever the test binds.
#[derive(Clone)]
pub(crate) struct Folder(
    pub(crate) PathBuf,
    #[allow(
        dead_code,
        reason = "held for its drop: the last handle removes the folder"
    )]
    Arc<Removal>,
);

/// The removal of a test's folder, at the drop of its last handle.
pub(crate) struct Removal(PathBuf);

impl Drop for Removal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The live processes' ids by the system's list; `None` where it cannot be read.
pub(crate) fn live_processes() -> Option<HashSet<u32>> {
    #[cfg(windows)]
    let (program, args) = ("tasklist", ["/fo", "csv", "/nh"]);
    #[cfg(not(windows))]
    let (program, args) = ("ps", ["-A", "-o", "pid="]);
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let field = |line: &str| -> Option<u32> {
        if cfg!(windows) {
            line.split(',').nth(1)?.trim_matches('"').parse().ok()
        } else {
            line.trim().parse().ok()
        }
    };
    Some(text.lines().filter_map(field).collect())
}

/// Once a run: removes the folders `ifpdf-view-<name>-<process>` that earlier runs left, of
/// processes no longer alive. A name ending in digits before the process
/// (a time stamp's) is not taken for a test's.
pub(crate) fn sweep_folders() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (Some(live), Ok(entries)) = (live_processes(), std::fs::read_dir(std::env::temp_dir()))
        else {
            return;
        };
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(rest) = name
                .to_str()
                .and_then(|name| name.strip_prefix("ifpdf-view-"))
            else {
                continue;
            };
            let Some((before, process)) = rest.rsplit_once('-') else {
                continue;
            };
            let before = before.rsplit('-').next().unwrap_or(before);
            if !digits(process) || process.len() > 10 || process.starts_with('0') || digits(before)
            {
                continue;
            }
            let Ok(process) = process.parse::<u32>() else {
                continue;
            };
            if process != std::process::id()
                && !live.contains(&process)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
            {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    });
}

impl Folder {
    pub(crate) fn new(name: &str) -> Folder {
        sweep_folders();
        let path = Folder::path(name);
        std::fs::create_dir_all(&path).expect("the folder is made");
        Folder(path.clone(), Arc::new(Removal(path)))
    }

    /// The path of the folder `name` of this process.
    pub(crate) fn path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ifpdf-view-{name}-{}", std::process::id()))
    }

    pub(crate) fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("the file is written");
        path
    }
}
