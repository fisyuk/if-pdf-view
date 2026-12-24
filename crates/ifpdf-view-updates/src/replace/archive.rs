//! The plain archive of Linux, a `.tar.gz` of one folder, unpacked beside the program's own.
//! Its size and checksum have passed by now; still nothing but regular files and folders with
//! ordinary names is taken from it.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::{Error, Stop};

/// Unpacks the one folder of the archive `package` as the new folder `to`.
pub fn unpack(package: &Path, to: &Path, stop: &Stop) -> Result<(), Error> {
    let file = File::open(package).map_err(disk)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(io::BufReader::new(file)));
    let mut top: Option<PathBuf> = None;
    folder(to).map_err(disk)?;
    for entry in archive.entries().map_err(broken)? {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let mut entry = entry.map_err(broken)?;
        let path = entry.path().map_err(broken)?.into_owned();
        let kind = entry.header().entry_type();
        let refused = || Error::Package(format!("{}: {kind:?}", path.display()));
        let plain = |part: Component<'_>| matches!(part, Component::Normal(_));
        if !(kind.is_file() || kind.is_dir()) || !path.components().all(plain) {
            return Err(refused());
        }
        let mut parts = path.components();
        let first = parts.next().map(|part| PathBuf::from(part.as_os_str()));
        let first = first.ok_or_else(refused)?;
        let inside = parts.as_path();
        if *top.get_or_insert_with(|| first.clone()) != first {
            return Err(refused());
        }
        let at = to.join(inside);
        if kind.is_dir() {
            if !at.is_dir() {
                folder(&at).map_err(disk)?;
            }
            continue;
        }
        if inside.as_os_str().is_empty() {
            return Err(refused());
        }
        if let Some(above) = at.parent().filter(|above| !above.is_dir()) {
            DirBuilder::new()
                .recursive(true)
                .mode(0o755)
                .create(above)
                .map_err(disk)?;
        }
        let runs = entry.header().mode().map_err(broken)? & 0o100 != 0;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if runs { 0o755 } else { 0o644 })
            .open(&at)
            .map_err(disk)?;
        io::copy(&mut entry, &mut file).map_err(disk)?;
    }
    match top {
        Some(_) => Ok(()),
        None => Err(Error::Package("an empty archive".to_string())),
    }
}

fn folder(at: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o755).create(at)
}

fn broken(error: io::Error) -> Error {
    Error::Package(error.to_string())
}

/// A full disk is told as such by whoever knows the package's size.
fn disk(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::Space(0),
        io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::UnexpectedEof => {
            broken(error)
        }
        _ => Error::Folder(error.to_string()),
    }
}

/// The file of the archive's folder that says what it is.
pub const MARKER: &str = "package.json";

/// [`MARKER`].
#[derive(Debug, Deserialize)]
pub struct Marker {
    format: u64,
    /// The program's id.
    pub product: String,
    /// [`System::name`](crate::System::name).
    pub system: String,
    /// Every file of the folder, this one too, with `/` between the parts of its path.
    files: Vec<String>,
}

impl Marker {
    /// The one of the folder `folder`.
    pub fn of(folder: &Path) -> Option<Marker> {
        let marker: Marker = super::read(&folder.join(MARKER))?;
        (marker.format == super::FORMAT).then_some(marker)
    }
}

/// Whether the folder at `place` holds nothing its marker does not list: whatever else lies in it
/// is the person's, and would go with the old version.
pub(super) fn is_pure(place: &Path) -> bool {
    let Some(marker) = Marker::of(place) else {
        return false;
    };
    let files: Vec<PathBuf> = marker.files.iter().map(PathBuf::from).collect();
    holds_only(place, Path::new(""), &files).unwrap_or(false)
}

fn holds_only(place: &Path, inside: &Path, files: &[PathBuf]) -> io::Result<bool> {
    for item in std::fs::read_dir(place.join(inside))? {
        let item = item?;
        let path = inside.join(item.file_name());
        let kind = item.file_type()?;
        let ours = match kind.is_dir() {
            true => {
                files.iter().any(|file| file.starts_with(&path)) && holds_only(place, &path, files)?
            }
            false => kind.is_file() && files.contains(&path),
        };
        if !ours {
            return Ok(false);
        }
    }
    Ok(true)
}
