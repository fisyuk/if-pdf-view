//! The channel between two copies of the program on Windows: a named pipe that the person's own
//! account alone may open. The running copy holds its first instance; a start writes one request
//! and reads one byte ([`crate::copies::bytes`]).

#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::ptr::null_mut;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_ELEVATION_TYPE, TOKEN_QUERY, TOKEN_USER, TokenElevationType,
    TokenElevationTypeFull, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken,
};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::Identity;
use crate::copies::bytes::{self, One};
use crate::copies::{Claimed, Given, PAUSE, Request, pipe_name};

/// What the system sets aside for each direction of a pipe.
const BUFFER: u32 = 64 * 1024;

/// The pipe of the running copy.
#[derive(Clone, Debug)]
pub(crate) struct Channel {
    name: String,
    /// The person's own SID.
    sid: String,
}

/// The pipe's first instance. What is asked before [`Claim::serve`] waits.
#[derive(Debug)]
pub(crate) struct Claim {
    channel: Channel,
    first: File,
}

/// What the system gave by `LocalAlloc`.
pub(super) struct Local(pub HLOCAL);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the system made it for this process to free, once.
        unsafe { LocalFree(self.0) };
    }
}

impl Channel {
    pub(crate) fn of(identity: &Identity) -> Option<Channel> {
        let sid = own_sid()?;
        let mut session = 0;
        // SAFETY: `session` outlives the call.
        let known = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) };
        if known == 0 {
            return None;
        }
        let name = pipe_name(identity, session, &sid)?;
        Some(Channel { name, sid })
    }

    /// An instance of the pipe, owned by the person's account and open to it alone: the system's own
    /// descriptor lets everyone read
    /// (<https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew>).
    fn instance(&self, first: bool) -> io::Result<File> {
        let sid = &self.sid;
        let descriptor = descriptor(&format!("O:{sid}D:P(A;;GA;;;{sid})"))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        let name = wide(&self.name);
        // SAFETY: the name ends with a zero; it, the attributes and their descriptor outlive the
        // call.
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &raw const attributes,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just made, and nothing else owns it.
        Ok(File::from(unsafe { OwnedHandle::from_raw_handle(pipe) }))
    }

    pub(crate) fn claim(&self) -> Claimed<Claim> {
        match self.instance(true) {
            Ok(first) => Claimed::Mine(Claim {
                channel: self.clone(),
                first,
            }),
            Err(error) if is(&error, ERROR_ACCESS_DENIED) || is(&error, ERROR_PIPE_BUSY) => {
                Claimed::Another
            }
            Err(error) => {
                tracing::warn!(%error, "no pipe: every start has its own window");
                Claimed::NoChannel
            }
        }
    }

    /// The pipe if it is free now: Windows has no queue for it.
    pub(crate) fn queue(&self) -> Option<Claim> {
        match self.claim() {
            Claimed::Mine(claim) => Some(claim),
            Claimed::Another | Claimed::NoChannel => None,
        }
    }

    /// Gives the request to the running copy, with the right to come to the front, and waits for its
    /// answer.
    pub(crate) fn give(&self, request: &Request) -> Given {
        self.ask(&bytes::written(request))
    }

    fn ask(&self, request: &[u8]) -> Given {
        let pipe = match self.open() {
            Ok(pipe) => pipe,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Given::Gone,
            Err(error) if is(&error, ERROR_PIPE_BUSY) => return Given::NotNow,
            Err(error) => {
                tracing::warn!(%error, "the running copy cannot be asked");
                return Given::Refused;
            }
        };
        // Another account may have made the name first.
        if owner(&pipe).as_ref() != Some(&self.sid) {
            tracing::warn!("the pipe is of another account");
            return Given::Refused;
        }
        let mut server = 0;
        // SAFETY: the pipe is open and `server` outlives the call; the second call takes a number.
        unsafe {
            if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &raw mut server) != 0 {
                AllowSetForegroundWindow(server);
            }
        }
        bytes::ask(&pipe, request)
    }

    /// The pipe's other end may learn who asks, and not act as them.
    fn open(&self) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&self.name)
    }
}

impl Claim {
    /// Answers every request from now on: by what `take` says, whether the files are taken; one with
    /// a value for a parameter not `named` is refused. Each connection has a thread of its own, so
    /// one that stops halfway holds up only itself.
    pub(crate) fn serve(
        self,
        named: Vec<&'static str>,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
    ) {
        let Claim { channel, first } = self;
        let (take, served) = (Arc::new((named, take)), Arc::default());
        let work = move || {
            let mut pipe = first;
            loop {
                One::wait(&served);
                // SAFETY: the pipe is open, and the call waits: it needs no `OVERLAPPED`.
                let connected = unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) };
                if connected == 0 && !is(&io::Error::last_os_error(), ERROR_PIPE_CONNECTED) {
                    // The one that asked is gone already; its thread sees that.
                    std::thread::sleep(PAUSE);
                }
                // Before the connected one is handed on: with none left the name would be free.
                let Some(next) = next(&channel) else {
                    tracing::warn!("no more files are taken from other copies");
                    return;
                };
                let connected = std::mem::replace(&mut pipe, next);
                let (take, one) = (take.clone(), One::of(&served));
                let thread = std::thread::Builder::new().name("another copy".to_string());
                let thread = thread.spawn(move || {
                    let _one = one;
                    let (named, take) = &*take;
                    // The end of the pipe would take the answer with it.
                    let answered = bytes::answer(&connected, named, take);
                    if let Err(error) = answered.and_then(|()| connected.sync_all()) {
                        tracing::info!(%error, "another copy asked nothing whole");
                    }
                });
                if let Err(error) = thread {
                    tracing::warn!(%error, "another copy is not answered");
                }
            }
        };
        let thread = std::thread::Builder::new().name("other copies".to_string());
        if let Err(error) = thread.spawn(work) {
            tracing::warn!(%error, "no files are taken from other copies");
        }
    }
}

/// The next instance of the pipe, tried for a second.
fn next(channel: &Channel) -> Option<File> {
    for _ in 0..50 {
        match channel.instance(false) {
            Ok(pipe) => return Some(pipe),
            Err(error) => tracing::warn!(%error, "no next instance of the pipe"),
        }
        std::thread::sleep(PAUSE);
    }
    None
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()) == Some(code)
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The security descriptor of its text.
pub(super) fn descriptor(text: &str) -> io::Result<Local> {
    let text = wide(text);
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `text` ends with a zero and, as `descriptor`, outlives the call.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor,
            null_mut(),
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Local(descriptor))
}

/// The text of an SID.
fn text(sid: PSID) -> Option<String> {
    let mut text = null_mut();
    // SAFETY: the callers' SID is whole and lives through the call, as `text` does.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return None;
    }
    taken(text)
}

/// A text the system made by `LocalAlloc`, which goes with it.
pub(super) fn taken(text: *mut u16) -> Option<String> {
    let _text = Local(text.cast());
    // SAFETY: the system's text ends with a zero.
    let units = unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        std::slice::from_raw_parts(text, length)
    };
    String::from_utf16(units).ok()
}

/// The account that owns the pipe.
fn owner(pipe: &File) -> Option<String> {
    let (mut owner, mut descriptor): (PSID, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
    // SAFETY: the pipe is open, and both outlive the call.
    let failed = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &raw mut descriptor,
        )
    };
    if failed != 0 {
        return None;
    }
    // The owner lies in the descriptor.
    let _descriptor = Local(descriptor);
    text(owner)
}

/// This process's token, open for reading.
fn token() -> Option<OwnedHandle> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `token` outlives the call; the process's own handle needs no closing.
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
    // SAFETY: the handle was just opened, and nothing else owns it.
    (opened != 0).then(|| unsafe { OwnedHandle::from_raw_handle(token) })
}

/// The SID of the account the process runs as.
pub(super) fn own_sid() -> Option<String> {
    let token = token()?;
    // The user and its SID, which has at most 68 bytes; of eight-byte words, for the pointer in it.
    let mut user = [0_u64; 32];
    let mut length = 0;
    // SAFETY: `user` is as large as the call is told, and both outlive it.
    let known = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &raw mut length,
        )
    };
    // SAFETY: the call filled `user` with a `TOKEN_USER`, aligned, whose SID lies in `user` too.
    (known != 0).then(|| text(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid }))?
}

/// Whether a person started the process as administrator, beside the rights they have at other
/// times (<https://learn.microsoft.com/en-us/windows/win32/api/winnt/ne-winnt-token_elevation_type>).
pub(crate) fn is_elevated() -> bool {
    let Some(token) = token() else {
        return false;
    };
    let mut kind: TOKEN_ELEVATION_TYPE = 0;
    let mut length = 0;
    // SAFETY: `kind` is as large as the call is told, and both outlive it.
    let known = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevationType,
            (&raw mut kind).cast(),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &raw mut length,
        )
    };
    known != 0 && kind == TokenElevationTypeFull
}


#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io::Write as _;
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::PathBuf;

    use super::*;
    use crate::copies::tests::shared;

    fn channel(name: &str) -> Channel {
        let process = std::process::id();
        Channel {
            name: format!(r"\\.\pipe\ifpdf-view-test.{process}.{name}"),
            sid: own_sid().expect("an account"),
        }
    }

    #[test]
    fn eight_starts() {
        shared::eight_starts(&channel("eight"));
    }

    #[test]
    fn a_hung_copy() {
        shared::a_hung_copy(&channel("hung"));
    }

    #[test]
    fn a_copy_that_ends() {
        shared::a_copy_that_ends(&channel("ends"));
    }

    #[test]
    fn after_no_request() {
        let channel = &channel("no-request");
        let name = OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD800, 0x61]);
        shared::after_no_request(channel, PathBuf::from(name), || {
            let mut cut = channel.open().expect("it is served");
            cut.write_all(&[1, 0, 0]).expect("written");
            shared::wrong_bytes(|request| channel.ask(request));
        });
    }

    #[test]
    fn a_start_with_values() {
        shared::a_start_with_values(&channel("values"));
    }

    /// a start without values has the bytes a copy of before takes.
    #[test]
    fn a_start_without_values() {
        let request = Request {
            until: 0x0102,
            paths: vec![PathBuf::from(r"C:\a")],
            ..Request::default()
        };
        let head = [1, 0, 0, 0, 24, 0, 0, 0];
        let until = [2, 1, 0, 0, 0, 0, 0, 0];
        let path = [1, 0, 0, 0, 4, 0, 0, 0, b'C', 0, b':', 0, b'\\', 0, b'a', 0];
        assert_eq!(
            bytes::written(&request),
            [&head[..], &until, &path].concat()
        );
    }
}
