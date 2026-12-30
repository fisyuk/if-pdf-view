//! The access lists of macOS, by the calls of `sys/acl.h`, `membership.h` and `sys/fcntl.h` that no
//! crate here has.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::fs::File;
use std::io;
use std::os::fd::FromRawFd as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::ptr::null_mut;

use ifpdf_view_drawing::AccessLists;

// `sys/unistd.h`, `sys/acl.h` and `sys/fcntl.h`.
const PC_EXTENDED_SECURITY_NP: c_int = 13;
const ACL_TYPE_EXTENDED: c_int = 0x100;
const FILESEC_MODE: c_int = 4;
const FILESEC_ACL: c_int = 5;
const O_WRONLY: c_int = 0x1;
const O_CREAT: c_int = 0x200;
const O_EXCL: c_int = 0x800;
const O_CLOEXEC: c_int = 0x100_0000;
/// `ENOENT`: what `acl_get_file` gives for a file without a list.
const NONE: i32 = 2;

unsafe extern "C" {
    fn pathconf(path: *const c_char, name: c_int) -> c_long;
    fn acl_get_file(path: *const c_char, kind: c_int) -> *mut c_void;
    fn acl_to_text(list: *mut c_void, length: *mut isize) -> *mut c_char;
    fn acl_from_text(text: *const c_char) -> *mut c_void;
    fn acl_free(object: *mut c_void) -> c_int;
    fn mbr_uid_to_uuid(uid: u32, uuid: *mut u8) -> c_int;
    fn filesec_init() -> *mut c_void;
    fn filesec_free(security: *mut c_void);
    fn filesec_set_property(security: *mut c_void, name: c_int, value: *const c_void) -> c_int;
    fn openx_np(path: *const c_char, flags: c_int, security: *mut c_void) -> c_int;
}

/// What the `acl_` calls made.
struct Acl(*mut c_void);

impl Drop for Acl {
    fn drop(&mut self) {
        // SAFETY: such a call made it for this process to free, once.
        unsafe { acl_free(self.0) };
    }
}

struct Security(*mut c_void);

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: `filesec_init` made it, and it is freed once.
        unsafe { filesec_free(self.0) };
    }
}

/// The pointer a call gave, or why it gave none.
fn some(pointer: *mut c_void) -> io::Result<*mut c_void> {
    if pointer.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(pointer)
}

fn zero(result: c_int) -> io::Result<()> {
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The UUID by which a list names the user the program runs as.
fn writer() -> io::Result<String> {
    let mut uuid = [0_u8; 16];
    // SAFETY: `uuid` has the 16 bytes the call fills.
    let error = unsafe { mbr_uid_to_uuid(rustix::process::geteuid().as_raw(), uuid.as_mut_ptr()) };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error));
    }
    let whole = u128::from_be_bytes(uuid);
    let text = format!("{whole:032X}");
    let parts = [
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..],
    ];
    Ok(parts.join("-"))
}

#[cfg(test)]
pub(super) fn list_of(file: &Path) -> io::Result<Option<String>> {
    list(&CString::new(file.as_os_str().as_bytes())?)
}

/// The list of the file `path`, `None` where it has none.
fn list(path: &CStr) -> io::Result<Option<String>> {
    // SAFETY: the path ends with a zero and outlives the call.
    let list = match some(unsafe { acl_get_file(path.as_ptr(), ACL_TYPE_EXTENDED) }) {
        Ok(list) => Acl(list),
        Err(error) if error.raw_os_error() == Some(NONE) => return Ok(None),
        Err(error) => return Err(error),
    };
    // SAFETY: the list is whole; no length is asked.
    let text = Acl(some(unsafe { acl_to_text(list.0, null_mut()) }.cast())?);
    // SAFETY: the text ends with a zero and lives until `text` goes.
    let text = unsafe { CStr::from_ptr(text.0.cast()) };
    Ok(Some(text.to_string_lossy().into_owned()))
}

/// The calls for [`ifpdf_view_drawing::TileStore::set_access_lists`].
#[derive(Debug)]
pub(crate) struct Lists;

impl AccessLists for Lists {
    fn of(&self, file: &Path) -> io::Result<Option<String>> {
        let path = CString::new(file.as_os_str().as_bytes())?;
        // SAFETY: the path ends with a zero and outlives the call.
        let keeps = unsafe { pathconf(path.as_ptr(), PC_EXTENDED_SECURITY_NP) };
        // An error is no answer: a list the volume does not take is refused at the first file.
        if keeps == 0 {
            return Ok(None);
        }
        Ok(Some(super::on_macos(list(&path)?.as_deref(), &writer()?)))
    }

    fn create(&self, path: &Path, list: &str) -> io::Result<File> {
        let (path, list) = (
            CString::new(path.as_os_str().as_bytes())?,
            CString::new(list)?,
        );
        let mode: u16 = 0o600;
        // SAFETY: the texts end with a zero; `mode` has the type of `mode_t`, and the property of the
        // list is the address of the pointer; all outlive the calls.
        let file = unsafe {
            let list = Acl(some(acl_from_text(list.as_ptr()))?);
            let security = Security(some(filesec_init())?);
            zero(filesec_set_property(
                security.0,
                FILESEC_MODE,
                (&raw const mode).cast(),
            ))?;
            zero(filesec_set_property(
                security.0,
                FILESEC_ACL,
                (&raw const list.0).cast(),
            ))?;
            let flags = O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC;
            openx_np(path.as_ptr(), flags, security.0)
        };
        if file < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the file was just opened, and nothing else owns it.
        Ok(unsafe { File::from_raw_fd(file) })
    }
}
