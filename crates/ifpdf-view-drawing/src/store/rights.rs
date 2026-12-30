//! The rights of what is written next to a PDF: each file guards itself, whoever made the
//! folder it lies in. It has the PDF's own access list from its first byte on, so nothing its folder
//! hands down reaches it; a folder keeps what was handed down to it and shows names alone.

use std::collections::HashMap;
use std::fmt::Debug;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The access lists of a system whose calls need `unsafe`: the application has them.
pub trait AccessLists: Debug + Send + Sync {
    /// The list of the files written next to `file`, as its system writes one: the file's own after the
    /// writer's full rights, and nothing that a folder hands down. `None` where a plain file is right:
    /// the volume keeps no lists, or the file is open to all.
    fn of(&self, file: &Path) -> io::Result<Option<String>>;

    /// A new file at `path`, an error where something has that name, open to write, under `list` from
    /// its making. On Unix of the mode 0600.
    fn create(&self, path: &Path, list: &str) -> io::Result<fs::File>;
}

/// The rights of each document open from one path, by its hash: a file put there since and opened anew
/// has its own, and what waits to be written of the first keeps the first's.
pub(super) type OfDocuments = Arc<Mutex<HashMap<[u8; 32], Rights>>>;

/// The rights of a PDF, read once at its opening. No write reads them from the path again: who may
/// write beside the PDF may put a file of their own there. One gap is left: the PDF's bytes are read
/// before the opening's look, and a file put there between the two gives its rights.
#[derive(Clone, Debug, Default)]
pub(super) struct Rights {
    /// Its mode and group; `None` where they could not be read: files and folders are the owner's
    /// alone.
    #[cfg(unix)]
    mode: Option<(u32, u32)>,
    /// Whether its access list is known: else nothing is written next to it.
    known: bool,
    /// The list by the application's calls; `None` for plain files.
    list: Option<String>,
    /// The list by the crate's own calls, as the system keeps it.
    #[cfg(target_os = "linux")]
    own: Option<Vec<u8>>,
    lists: Option<Arc<dyn AccessLists>>,
}

impl PartialEq for Rights {
    fn eq(&self, other: &Rights) -> bool {
        #[cfg(unix)]
        let same = self.mode == other.mode;
        #[cfg(not(unix))]
        let same = true;
        #[cfg(target_os = "linux")]
        let same = same && self.own == other.own;
        same && (self.known, &self.list) == (other.known, &other.list)
    }
}

impl Eq for Rights {}

impl Rights {
    /// Those of `file`, a canonical path; its drive may hang. On a system whose calls the application
    /// has, its list is unknown without them (`lists`), so nothing is written next to it: a plain file
    /// would take what its folder hands down.
    pub fn of(file: &Path, lists: Option<Arc<dyn AccessLists>>) -> Rights {
        let list = match &lists {
            Some(lists) => lists.of(file),
            #[cfg(target_os = "linux")]
            None => Ok(None),
            #[cfg(not(target_os = "linux"))]
            None => Err(io::Error::other("the application gives no calls for it")),
        };
        #[cfg(target_os = "linux")]
        let own = linux::list(file);
        #[cfg(target_os = "linux")]
        let list = match &own {
            Ok(_) => list,
            Err(error) => Err((*error).into()),
        };
        if let Err(error) = &list {
            tracing::debug!(%error, "the access list of a file cannot be read");
        }
        Rights {
            #[cfg(unix)]
            mode: fs::metadata(file).ok().map(|meta| {
                use std::os::unix::fs::MetadataExt as _;
                (meta.mode(), meta.gid())
            }),
            known: list.is_ok(),
            list: list.ok().flatten(),
            #[cfg(target_os = "linux")]
            own: own.ok().flatten(),
            lists,
        }
    }

    /// Whether anything may be written next to the PDF.
    pub fn allow(&self) -> io::Result<()> {
        let unknown = || io::Error::other("the access list of the file could not be read");
        self.known.then_some(()).ok_or_else(unknown)
    }

    /// A new file at `path` with these rights: under the PDF's list from its making where the
    /// application gives the calls, else the owner's alone; then the PDF's group, where that can be
    /// given, and its mode ([`file_mode`]). Never a plain file where the list was refused: in a folder
    /// prepared by a stranger that would be the leak.
    pub fn create(&self, path: &Path) -> io::Result<fs::File> {
        self.allow()?;
        let file = match (&self.list, &self.lists) {
            (Some(list), Some(lists)) => lists.create(path, list)?,
            _ => {
                let mut new = fs::OpenOptions::new();
                new.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
                new.open(path)?
            }
        };
        #[cfg(unix)]
        self.give(&file);
        Ok(file)
    }

    /// The group, on Linux the list, then the mode, which sets that list's mask; a file with less keeps
    /// 0600, under which an inherited list opens nothing (acl(5)).
    #[cfg(unix)]
    fn give(&self, file: &fs::File) {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, fchown};
        let Some((mode, group)) = self.mode else {
            return;
        };
        fchown(file, None, Some(group)).ok();
        let same = file.metadata().is_ok_and(|file| file.gid() == group);
        #[cfg(target_os = "linux")]
        if !linux::give(file, self.own.as_deref(), same) {
            return;
        }
        let mode = fs::Permissions::from_mode(file_mode(mode, same));
        file.set_permissions(mode).ok();
    }

    /// Makes `folder`, closed to all others at first, then with the PDF's group and mode.
    pub fn make_folder(&self, folder: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            fs::DirBuilder::new().mode(0o700).create(folder)?;
            self.give_folder(folder)
        }
        #[cfg(not(unix))]
        fs::create_dir(folder)
    }

    /// Gives the `folder` just made the PDF's group and mode, by its handle. Who may write beside the
    /// PDF may have put something else at its name since: a link, a file, a folder of another owner, or
    /// one of the user's own with something in it is an error, and stays as it is. So is the new folder
    /// itself where another View of the same user has made its own in it meanwhile: it stays closed, for
    /// by its names it cannot be told from another PDF's cache renamed to this one's. An error in the
    /// group or the mode leaves the folder closed and is no refusal. Closed it stays on Linux too where
    /// the PDF has a list: the group's bits of its mode are the list's mask (acl(5)), and a mode cannot
    /// say whom the list keeps out.
    #[cfg(unix)]
    pub(super) fn give_folder(&self, folder: &Path) -> io::Result<()> {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, fchown};

        use rustix::fs::{Dir, Mode, OFlags, open};

        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let folder = fs::File::from(open(folder, flags, Mode::empty())?);
        let meta = folder.metadata()?;
        let own = meta.is_dir() && meta.uid() == rustix::process::geteuid().as_raw();
        let itself = |name: &[u8]| matches!(name, b"." | b"..");
        let empty = || -> io::Result<bool> {
            for entry in Dir::read_from(&folder)? {
                if !itself(entry?.file_name().to_bytes()) {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        if !own || !empty()? {
            return Err(io::Error::other("another folder has the new one's name"));
        }
        #[cfg(target_os = "linux")]
        if self.own.is_some() {
            return Ok(());
        }
        if let Some((mode, group)) = self.mode {
            fchown(&folder, None, Some(group)).ok();
            let same = folder.metadata().is_ok_and(|folder| folder.gid() == group);
            let mode = fs::Permissions::from_mode(folder_mode(mode, same));
            folder.set_permissions(mode).ok();
        }
        Ok(())
    }
}

/// The rights of a folder next to a PDF of the rights `file`: who reads the PDF may go in and read,
/// who writes it may write, the owner all. Where the folder's group is not the PDF's (`same`), it and
/// the others get only what the PDF gives its group and the others alike: the PDF's group reads it as
/// others.
#[cfg(unix)]
pub(super) fn folder_mode(file: u32, same: bool) -> u32 {
    let class = |bits: u32| (bits & 6) | ((bits & 4) >> 2);
    let (group, others) = ((file >> 3) & 7, file & 7);
    let both = group & others;
    let (group, others) = if same { (group, others) } else { (both, both) };
    0o700 | (class(group) << 3) | class(others)
}

/// The rights of a file of the cache next to a PDF of the rights `pdf`: who reads the PDF reads it,
/// the owner alone writes it, for a file is replaced, never written over. `same` as for
/// [`folder_mode`].
#[cfg(unix)]
pub(super) fn file_mode(pdf: u32, same: bool) -> u32 {
    folder_mode(pdf, same) & 0o644
}

/// The POSIX access list, by calls that need no `unsafe`.
#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::path::Path;

    use rustix::fs::{XattrFlags, fremovexattr, fsetxattr, getxattr};
    use rustix::io::Errno;

    /// <https://man7.org/linux/man-pages/man7/xattr.7.html>
    pub const ACCESS: &str = "system.posix_acl_access";
    /// The most bytes of an attribute's value there.
    const MOST: usize = 64 << 10;

    /// Whether the error says that there is no list, or none on this file system.
    fn none(error: Errno) -> bool {
        matches!(error, Errno::NODATA | Errno::OPNOTSUPP)
    }

    /// The list of `file`, as the system keeps it.
    pub fn list(file: &Path) -> Result<Option<Vec<u8>>, Errno> {
        let mut bytes = vec![0; MOST];
        match getxattr(file, ACCESS, &mut bytes[..]) {
            Ok(length) => {
                bytes.truncate(length);
                Ok(Some(bytes))
            }
            Err(error) if none(error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Gives a new `file` the PDF's `list` where it has the PDF's group too (`same`), else takes away
    /// the inherited one; whether the mode may follow. Not where the PDF has a list and the group is
    /// another: the list may give someone less than the others get.
    pub fn give(file: &File, list: Option<&[u8]>, same: bool) -> bool {
        let done = match list {
            Some(list) if same => fsetxattr(file, ACCESS, list, XattrFlags::empty()),
            _ => match fremovexattr(file, ACCESS) {
                Err(error) if none(error) => Ok(()),
                done => done,
            },
        };
        done.is_ok() && (list.is_none() || same)
    }
}
