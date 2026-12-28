//! The exchange by system: the new version staged, put in the place of the old one, and the old
//! one put back.

use std::io;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(any(unix, windows))]
use std::process::Command;
use std::time::Duration;

use super::Beside;

/// Exchanges what waits beside `place`, at `beside.staged`, with what stands there, in one act
/// where the volume has it: macOS "atomically swapped" (`renamex_np`, `RENAME_SWAP`), Linux
/// `renameat2` with `RENAME_EXCHANGE`. Else [`by_renames`].
#[cfg(unix)]
pub(super) fn swap(beside: &Beside, place: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;

    let staged = &beside.staged;
    match renameat_with(CWD, staged, CWD, place, RenameFlags::EXCHANGE) {
        Ok(()) => {}
        // Nothing at `staged`: renames have left it aside.
        Err(Errno::NOTSUP | Errno::INVAL | Errno::NOSYS | Errno::NOENT) => {
            by_renames(beside, place)?;
        }
        Err(error) => return Err(error.into()),
    }
    // The exchange is made: a flush that fails is no failure of it.
    if let Some(folder) = place.parent()
        && let Err(error) = super::sync_folder(folder)
    {
        tracing::warn!(%error, "the folder of the program is not flushed");
    }
    Ok(())
}

/// The one of the two names beside the place that holds what is to go there.
#[cfg(unix)]
pub(super) fn waiting(beside: &Beside) -> Option<&PathBuf> {
    let names = [&beside.staged, &beside.aside];
    names.into_iter().find(|path| super::is_there(path))
}

/// The exchange in three steps: between two of them the old version lies whole beside its place.
/// The second is the exchange, and undoes the first when it fails; after a third that fails what
/// stood at the place stays at the free name, where [`waiting`] finds it.
#[cfg(unix)]
fn by_renames(beside: &Beside, place: &Path) -> io::Result<()> {
    use std::fs::rename;
    let from = waiting(beside).ok_or(io::ErrorKind::NotFound)?;
    let free = match *from == beside.staged {
        true => &beside.aside,
        false => &beside.staged,
    };
    rename(place, free)?;
    if let Err(error) = rename(from, place) {
        rename(free, place)?;
        return Err(error);
    }
    if let Err(error) = rename(free, from) {
        tracing::warn!(%error, "the exchanged version stays aside");
    }
    Ok(())
}

/// There, back, and back from the other name, as after a third rename that failed.
#[cfg(unix)]
#[test]
fn renames_exchange_from_either_name() {
    use std::fs::{read, rename, write};
    let folder = std::env::temp_dir().join(format!("ifpdf-renames-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let place = folder.join("program");
    let beside = Beside::of(crate::System::LinuxX64Archive, &place, "try");
    let other = || read(waiting(&beside).unwrap()).unwrap();
    write(&place, "old").unwrap();
    assert!(by_renames(&beside, &place).is_err(), "nothing to put there");
    assert_eq!(read(&place).unwrap(), b"old");
    write(&beside.staged, "new").unwrap();
    for stands in ["new", "old", "new"] {
        by_renames(&beside, &place).unwrap();
        assert_eq!(read(&place).unwrap(), stands.as_bytes());
        assert_ne!(other(), stands.as_bytes());
    }
    rename(&beside.staged, &beside.aside).unwrap();
    swap(&beside, &place).unwrap();
    assert_eq!(read(&place).unwrap(), b"old");
    assert_eq!(other(), b"new");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// How long one of the two tries of [`detach`] may take.
pub(super) const DETACH: Duration = Duration::from_secs(20);

/// Detaches the image at `mount`; what is not attached is no failure.
pub(super) fn detach(mount: &Path) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let limit = DETACH;
    for force in [false, true] {
        let mut command = Command::new("/usr/bin/hdiutil");
        command.arg("detach").arg(mount);
        command.args(force.then_some("-force"));
        let ended = super::run(super::quiet(&mut command), limit, &crate::Stop::new());
        if matches!(ended, Ok(Some(status)) if status.success()) {
            return;
        }
        if !is_mount(mount) {
            return;
        }
    }
    tracing::warn!(mount = %mount.display(), "the image is still attached");
}

/// Whether another volume begins at `folder`.
fn is_mount(folder: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let device = |path: &Path| std::fs::metadata(path).map(|what| what.dev()).ok();
        folder
            .parent()
            .is_some_and(|up| device(folder) != device(up))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        false
    }
}

/// The new version out of the package, whole and on the disk, at `beside.staged`.
#[cfg(unix)]
pub(super) mod stage {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::super::{Beside, Limits, Log, MOUNT, Mark, archive, run, sync, sync_folder};
    use crate::{Error, Stop, System};

    pub(in super::super) struct Stage<'a> {
        pub folder: &'a Path,
        pub mark: &'a Mark,
        pub beside: &'a Beside,
        pub limits: &'a Limits,
        pub log: &'a Log,
        pub stop: &'a Stop,
    }

    impl Stage<'_> {
        pub fn stage(&self, system: System, package: &Path) -> Result<(), Error> {
            match system {
                System::MacosUniversal => self.image(package)?,
                _ => archive::unpack(package, &self.beside.staged, self.stop)?,
            }
            let flushed = sync(&self.beside.staged).and_then(|()| {
                sync_folder(self.beside.staged.parent().unwrap_or(&self.beside.staged))
            });
            flushed.map_err(|error| Error::Folder(error.to_string()))
        }

        /// The one bundle of the disk image, copied by the system's own `ditto`.
        fn image(&self, package: &Path) -> Result<(), Error> {
            let mount = self.folder.join(format!("{MOUNT}{}", self.mark.attempt));
            std::fs::create_dir(&mount).map_err(|error| Error::Folder(error.to_string()))?;
            let attached = Attached(mount);
            let mut attach = Command::new("/usr/bin/hdiutil");
            attach
                .args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
                .arg(&attached.0)
                .arg(package);
            self.tool("hdiutil", &mut attach)?;
            let bundle = one_bundle(&attached.0)
                .ok_or_else(|| Error::Package("not one bundle in the image".to_string()))?;
            let staged = &self.beside.staged;
            self.ditto(&bundle, staged)?;
            drop(attached);
            let mut verify = Command::new("/usr/bin/codesign");
            verify.args(["--verify", "--deep", "--strict"]).arg(staged);
            (self.tool("codesign", &mut verify)).map_err(|error| match error {
                Error::Exchange(words) => Error::Package(words),
                error => error,
            })
        }

        /// Copies the bundle `from` to `to` with its links, its attributes and its seal.
        pub fn ditto(&self, from: &Path, to: &Path) -> Result<(), Error> {
            let mut ditto = Command::new("/usr/bin/ditto");
            self.tool("ditto", ditto.arg(from).arg(to))
        }

        /// Runs a tool of the system to its end; what it says goes to the helper's log.
        fn tool(&self, name: &str, command: &mut Command) -> Result<(), Error> {
            command
                .stdin(std::process::Stdio::null())
                .stdout(self.log.output())
                .stderr(self.log.output());
            match run(command, self.limits.tool, self.stop) {
                Ok(Some(status)) if status.success() => Ok(()),
                _ if self.stop.is_stopped() => Err(Error::Stopped),
                Ok(Some(status)) => Err(Error::Exchange(format!("{name}: {status}"))),
                Ok(None) => Err(Error::Exchange(format!("{name} gave no answer"))),
                Err(error) => Err(Error::Exchange(format!("{name}: {error}"))),
            }
        }
    }

    /// An attached image, detached on every way out.
    struct Attached(PathBuf);

    impl Drop for Attached {
        fn drop(&mut self) {
            super::detach(&self.0);
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    fn one_bundle(mount: &Path) -> Option<PathBuf> {
        let items = std::fs::read_dir(mount).ok()?.flatten();
        let mut bundles = items
            .map(|item| item.path())
            .filter(|path| path.extension() == Some(OsStr::new("app")) && path.is_dir());
        let bundle = bundles.next()?;
        bundles.next().is_none().then_some(bundle)
    }
}

/// Windows: the installed program is free, so that no copy of it runs: it opens for writing,
/// sharing nothing.
#[cfg(windows)]
pub(super) fn free(program: &Path, limit: Duration) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt as _;
    super::retry(limit, || {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).share_mode(0).open(program).map(drop)
    })
}

/// Windows: runs the setup over the folder of `program`; how it ended goes to the log alone.
/// `/D` is last and without quotes (https://nsis.sourceforge.io/Docs/Chapter3.html, 3.2.1).
#[cfg(windows)]
pub(super) fn setup(
    package: &Path,
    program: &Path,
    limit: Duration,
    log: &super::Log,
) -> io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    let folder = program.parent().unwrap_or(program);
    let mut last = std::ffi::OsString::from("/D=");
    last.push(folder);
    let mut command = Command::new(package);
    command.raw_arg("/S").raw_arg(last);
    let ended = super::run(super::quiet(&mut command), limit, &crate::Stop::new())?;
    log.line(&format!("the setup ended: {ended:?}"));
    Ok(())
}

/// Windows: puts the old version `old`, the helper's own file, back in the place of `program`.
#[cfg(windows)]
pub(super) fn put_back(
    old: &Path,
    program: &Path,
    beside: &Beside,
    limit: Duration,
) -> io::Result<()> {
    if std::fs::read(old)? == std::fs::read(program).unwrap_or_default() {
        return Ok(());
    }
    super::copy(old, &beside.staged)?;
    if super::retry(limit, || std::fs::rename(&beside.staged, program)).is_ok() {
        return Ok(());
    }
    // A program that runs may be renamed, not replaced.
    std::fs::rename(program, &beside.aside)?;
    std::fs::rename(&beside.staged, program)
}
