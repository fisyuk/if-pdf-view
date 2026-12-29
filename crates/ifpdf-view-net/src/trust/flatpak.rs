//! The roots of the host inside a Flatpak. The verifier of Linux reads the certificate files of
//! the runtime, and Flatpak hands the host's roots in by p11-kit alone, so a root an office put
//! into its machines is had from p11-kit's `trust`.
//! The list is read anew at each call: a root taken away on the host stops
//! working.
//!
//! Built on every Unix for the tests, which put a program of their own in `trust`'s place.

use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject as _;

/// The pause between two looks at whether the program has ended.
const LOOK: Duration = Duration::from_millis(10);

/// The host's roots on this computer. It waits for a program, 5 s at most.
#[cfg(target_os = "linux")]
pub(super) fn of_this_computer() -> Vec<CertificateDer<'static>> {
    // Every Flatpak sandbox has the file.
    let mark = Path::new("/.flatpak-info");
    added(mark, Path::new("trust"), Duration::from_secs(5))
}

/// The roots to add to those the verifier reads: none outside a Flatpak, where `mark` is not, and
/// none when `program` gives none within `limit`. In a Flatpak the program's log gets one line,
/// with no names.
pub(super) fn added(mark: &Path, program: &Path, limit: Duration) -> Vec<CertificateDer<'static>> {
    let Some(read) = read(mark, program, limit) else {
        return Vec::new();
    };
    let (roots, reason) = match read {
        Ok(roots) => (roots, "read"),
        Err(reason) => (Vec::new(), reason),
    };
    tracing::warn!(
        roots = roots.len(),
        reason,
        "the roots of the Flatpak's host"
    );
    roots
}

/// The roots of `program`'s list that can stand as roots, or why there is none; `None` outside a
/// Flatpak, where nothing is run.
fn read(
    mark: &Path,
    program: &Path,
    limit: Duration,
) -> Option<Result<Vec<CertificateDer<'static>>, &'static str>> {
    mark.exists().then(|| extract(program, limit))
}

fn extract(program: &Path, limit: Duration) -> Result<Vec<CertificateDer<'static>>, &'static str> {
    let folder = Folder::new().ok_or("no temporary folder")?;
    let file = folder.0.join("roots.pem");
    run(program, &file, limit)?;
    let text = std::fs::read(&file).map_err(|_| "no list to read")?;
    let mut store = RootCertStore::empty();
    let roots: Vec<_> = CertificateDer::pem_slice_iter(&text)
        .filter_map(Result::ok)
        // One the verifier cannot take would fail it whole.
        .filter(|root| store.add(root.clone()).is_ok())
        .collect();
    if roots.is_empty() {
        return Err("no root in the list");
    }
    Ok(roots)
}

/// Runs `program` as `trust`, with no shell, to write the list into `file`; past `limit` it is
/// stopped.
fn run(program: &Path, file: &Path, limit: Duration) -> Result<(), &'static str> {
    let mut child = Command::new(program)
        .args([
            "extract",
            "--format=pem-bundle",
            "--filter=ca-anchors",
            "--purpose=server-auth",
        ])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => "no trust program",
            _ => "the program did not start",
        })?;
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("the program failed"),
            Ok(None) if began.elapsed() < limit => thread::sleep(LOOK),
            other => {
                // Neither has anything to tell: the program may have just ended.
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other {
                    Ok(_) => "the program ran over its time",
                    Err(_) => "the program could not be waited for",
                });
            }
        }
    }
}

/// A fresh folder of this user alone among the temporary ones, removed with what is in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Option<Folder> {
        let name: String = super::random()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let path = std::env::temp_dir().join(format!("ifpdf-view-roots-{name}"));
        // Refused where something stands there already.
        DirBuilder::new().mode(0o700).create(&path).ok()?;
        Some(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The system clears what stays among the temporary files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[path = "flatpak_tests.rs"]
mod tests;
