//! Whether a copy of the program can replace itself, found once its package is whole and before
//! a button is offered.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::{Mark, Os, Own, Uninstall, hold, place, quiet, run};
use crate::signed::Description;
use crate::{Build, Stop, System, fetch};

/// In a Flatpak's own files: the address of the repository its updates come from, one line.
///
pub const REPOSITORY: &str = "share/updates/repository";

/// What code signed with a Developer ID satisfies: a chain that ends at Apple, the certificate of
/// the Developer ID authority, and one of Developer ID Application under it
/// (https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements).
const DEVELOPER_ID: &str = "anchor apple generic \
    and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
    and certificate leaf[field.1.2.840.113635.100.6.1.13] exists";
/// How long the system's check of the signature may take: it reads the whole bundle.
const CHECK: Duration = Duration::from_secs(30);

/// The way of this copy to its next version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// One press; on Windows with the uninstall key that names the program's folder.
    Itself(Option<Uninstall>),
    /// The system installs it when the program asks: a Flatpak, by its desktop's portal.
    Portal,
    /// The person installs it; the reason, where the copy could have done it elsewhere.
    ByHand(Option<Reason>),
}

/// Why a copy cannot replace itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// macOS: the system runs it from a folder of its own (App Translocation), for it came as a
    /// download and was not moved since.
    Moved,
    /// macOS: it runs from the disk image.
    Image,
    /// macOS: it carries the label of a download, and is not signed with a Developer ID.
    Download,
    /// It lies on a network drive.
    Network,
    /// Its cache folder has no locks.
    Locks,
    /// Windows: no uninstall key of the person names its folder, or several do.
    Installer,
    /// It may not write into the folder it lies in.
    Folder,
    /// Linux: its folder holds files that are not of the archive.
    Others,
    /// Flatpak: the version needs permissions the installed one does not have.
    Permissions,
    /// Flatpak: the repository gave a build other than the signed one.
    Another,
}

/// The way of the program `own` to the version `of`, the first reason that holds.
pub fn way(own: &Own<'_>, of: &Description, os: &dyn Os) -> Way {
    let system = own.asked.system;
    if system == System::LinuxX64Flatpak && of.ostree.is_some() && has_repository(own.file) {
        return Way::Portal;
    }
    let Some(place) = place(system, own.file) else {
        return Way::ByHand(None);
    };
    if system == System::MacosUniversal && place.iter().any(|part| part == "AppTranslocation") {
        return Way::ByHand(Some(Reason::Moved));
    }
    if system == System::MacosUniversal && on_an_image(&place) {
        return Way::ByHand(Some(Reason::Image));
    }
    if system == System::MacosUniversal && is_labeled(&place) && !os.has_developer_id(&place) {
        return Way::ByHand(Some(Reason::Download));
    }
    if os.is_remote(&place) {
        return Way::ByHand(Some(Reason::Network));
    }
    let folder = own.folder();
    let locks = fetch::make(&folder).and_then(|()| hold(&folder).map(drop));
    if let Err(error) = locks
        && error.kind() != io::ErrorKind::WouldBlock
    {
        tracing::warn!(%error, "the exchange folder gives no lock");
        return Way::ByHand(Some(Reason::Locks));
    }
    let mut uninstall = None;
    if system == System::WindowsX64 {
        let mut keys = os.uninstall(place.parent().unwrap_or(&place));
        uninstall = keys.pop();
        if uninstall.is_none() || !keys.is_empty() {
            return Way::ByHand(Some(Reason::Installer));
        }
    }
    if let Err(error) = writes_beside(own, &place) {
        tracing::info!(%error, "the program's folder is not its own to write");
        return Way::ByHand(Some(Reason::Folder));
    }
    #[cfg(unix)]
    if system == System::LinuxX64Archive && !super::archive::is_pure(&place) {
        return Way::ByHand(Some(Reason::Others));
    }
    Way::Itself(uninstall)
}

/// Whether the Flatpak whose program is `file`, `<its files>/bin/<program>`, came with the address
/// of a repository.
pub fn has_repository(file: &Path) -> bool {
    let files = file.parent().and_then(Path::parent);
    let address = files.map(|files| std::fs::read_to_string(files.join(REPOSITORY)));
    matches!(address, Some(Ok(address)) if !address.trim().is_empty())
}

/// Writes one empty file where the new version is staged, and deletes it; what lies at `place`
/// has the owner of that file.
fn writes_beside(own: &Own<'_>, place: &Path) -> io::Result<()> {
    let build = own.build().or_else(|| Build::new("0.0.0", 0));
    let build = build.ok_or(io::ErrorKind::InvalidInput)?;
    let name = format!(".{}.trial", Mark::new(&build).attempt);
    let path: PathBuf = place.with_file_name(name);
    let file = File::options().write(true).create_new(true).open(&path)?;
    let owner = same_owner(&file, place);
    drop(file);
    std::fs::remove_file(&path)?;
    match owner? {
        true => Ok(()),
        false => Err(io::ErrorKind::PermissionDenied.into()),
    }
}

#[cfg(unix)]
fn same_owner(file: &File, place: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(file.metadata()?.uid() == std::fs::metadata(place)?.uid())
}

#[cfg(not(unix))]
fn same_owner(_file: &File, _place: &Path) -> io::Result<bool> {
    Ok(true)
}

/// Whether the bundle runs from a volume that cannot be written.
fn on_an_image(place: &Path) -> bool {
    #[cfg(unix)]
    let fixed = rustix::fs::statvfs(place)
        .is_ok_and(|disk| disk.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY));
    #[cfg(not(unix))]
    let fixed = {
        let _ = place;
        false
    };
    fixed
}

/// Whether `place` carries the label of a download.
fn is_labeled(place: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut value = [0; 256];
        let label = rustix::fs::getxattr(place, "com.apple.quarantine", &mut value[..]);
        // A longer value is a label too.
        matches!(label, Ok(_) | Err(rustix::io::Errno::RANGE))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = place;
        false
    }
}

/// Whether the bundle at `place` is signed with a Developer ID, by the system's own check; false
/// too when that fails or takes too long.
pub(super) fn has_developer_id(place: &Path) -> bool {
    let mut verify = Command::new("/usr/bin/codesign");
    verify
        .arg("--verify")
        .arg(format!("-R={DEVELOPER_ID}"))
        .arg(place);
    let ended = run(quiet(&mut verify), CHECK, &Stop::new());
    let is = matches!(ended, Ok(Some(status)) if status.success());
    if !is {
        tracing::info!(?ended, "a labeled copy without a Developer ID signature");
    }
    is
}

/// Whether `place` lies on a share of the network: macOS, a volume without `MNT_LOCAL`; Linux, the
/// type of NFS, SMB or CIFS (https://man7.org/linux/man-pages/man2/statfs.2.html).
#[cfg(unix)]
pub(super) fn is_remote(place: &Path) -> bool {
    let Ok(disk) = rustix::fs::statfs(place) else {
        return false;
    };
    #[cfg(target_os = "macos")]
    {
        // `MNT_LOCAL` of <sys/mount.h>.
        disk.f_flags & 0x1000 == 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        // NFS_SUPER_MAGIC, SMB_SUPER_MAGIC, CIFS_MAGIC_NUMBER, SMB2_MAGIC_NUMBER.
        const NETWORK: [u32; 4] = [0x6969, 0x517b, 0xff53_4d42, 0xfe53_4d42];
        NETWORK.contains(&(disk.f_type as u32))
    }
}
