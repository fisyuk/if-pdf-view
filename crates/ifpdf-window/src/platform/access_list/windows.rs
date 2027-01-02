//! The access lists of Windows, as texts of security descriptors.

#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::Path;
use std::ptr::null_mut;

use ifpdf_view_drawing::AccessLists;
use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetVolumeInformationByHandleW, READ_CONTROL,
};

use crate::platform::pipe::{Local, descriptor, own_sid, taken};

/// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumeinformationbyhandlew>
const FILE_PERSISTENT_ACLS: u32 = 8;

/// The text of the access list of `file`, open to read it.
pub(super) fn list(file: &File) -> io::Result<String> {
    let mut security: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the file is open, and `security` outlives the call.
    let error = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut security,
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error.cast_signed()));
    }
    let security = Local(security);
    let mut text = null_mut();
    // SAFETY: the descriptor is whole and, as `text`, outlives the call.
    let made = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            security.0,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            null_mut(),
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    taken(text).ok_or_else(|| io::Error::other("the text of an access list is broken"))
}

/// `file` open for [`list`] alone.
pub(super) fn open(file: &Path) -> io::Result<File> {
    File::options().access_mode(READ_CONTROL).open(file)
}

/// Whether the volume of `file` keeps access lists; so taken where it does not say, as a share may not.
fn keeps(file: &File) -> bool {
    let mut flags = 0;
    // SAFETY: the file is open, and `flags` outlives the call; nothing else is asked.
    let said = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &raw mut flags,
            null_mut(),
            0,
        )
    };
    said == 0 || flags & FILE_PERSISTENT_ACLS != 0
}

/// The calls for [`ifpdf_view_drawing::TileStore::set_access_lists`].
#[derive(Debug)]
pub(crate) struct Lists;

impl AccessLists for Lists {
    fn of(&self, file: &Path) -> io::Result<Option<String>> {
        let file = open(file)?;
        if !keeps(&file) {
            return Ok(None);
        }
        let sid = own_sid().ok_or_else(|| io::Error::other("the user has no SID"))?;
        Ok(super::on_windows(&list(&file)?, &sid))
    }

    fn create(&self, path: &Path, list: &str) -> io::Result<File> {
        let descriptor = descriptor(list)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the path ends with a zero; it, the attributes and their descriptor outlive the call.
        let file = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                &raw const attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if file == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just made, and nothing else owns it.
        Ok(unsafe { File::from_raw_handle(file) })
    }
}
