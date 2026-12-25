//! The channel between two copies of the program on Windows: a named pipe that the person's own
//! account alone may open. The running copy holds its first instance; a start writes one request
//! and reads one byte.
//!
//! Whatever its version, a request begins with that version and the length of the rest, four bytes
//! each, the lowest first. The rest of this version: `until` in eight bytes, the count of the paths
//! in four, and of each path the count of its UTF-16 units in four and the units.

#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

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
use crate::copies::{BYTES, Claimed, Given, PATHS, Request, pipe_name};

const VERSION: u32 = 1;
/// The longest rest of a request.
const REST: usize = 8 + 4 + 4 * PATHS + 2 * BYTES;
const NOT_NOW: u8 = 0;
const TAKEN: u8 = 1;
const REFUSED: u8 = 2;
/// The connections served at once.
const SERVED: usize = 32;
const PAUSE: Duration = Duration::from_millis(20);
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
struct Local(HLOCAL);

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
        let rights = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})"));
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `rights` ends with a zero and, as `descriptor`, outlives the call.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rights.as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                null_mut(),
            )
        };
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor = Local(descriptor);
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
        self.ask(&written(VERSION, request))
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
        let mut answer = [0];
        let asked = (&pipe).write_all(request);
        match asked.and_then(|()| (&pipe).read_exact(&mut answer)) {
            Ok(()) => match answer {
                [TAKEN] => Given::Taken,
                [NOT_NOW] => Given::NotNow,
                _ => Given::Refused,
            },
            Err(_) => Given::Gone,
        }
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
    /// Answers every request from now on: by what `take` says, whether the files are taken. Each
    /// connection has a thread of its own, so one that stops halfway holds up only itself.
    pub(crate) fn serve(self, take: impl Fn(Request) -> bool + Send + Sync + 'static) {
        let Claim { channel, first } = self;
        let (take, served) = (Arc::new(take), Arc::new(AtomicUsize::new(0)));
        let work = move || {
            let mut pipe = first;
            loop {
                while served.load(Ordering::Acquire) >= SERVED {
                    std::thread::sleep(PAUSE);
                }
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
                    if let Err(error) = answer(&connected, &*take) {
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

/// One of the connections served.
struct One(Arc<AtomicUsize>);

impl One {
    fn of(served: &Arc<AtomicUsize>) -> One {
        served.fetch_add(1, Ordering::AcqRel);
        One(served.clone())
    }
}

impl Drop for One {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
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

/// Reads one request and answers it. An error: it was cut short.
fn answer(pipe: &File, take: &impl Fn(Request) -> bool) -> io::Result<()> {
    let mut pipe = pipe;
    let mut head = [0; 8];
    pipe.read_exact(&mut head)?;
    let mut head = &head[..];
    let version = number(&mut head);
    let length = number(&mut head).and_then(|length| usize::try_from(length).ok());
    // Nothing is set aside for one that is too long.
    let length = length.filter(|length| *length <= REST);
    let request = match length {
        Some(length) => {
            let mut rest = vec![0; length];
            // One of another version too: what asks writes to the end before it reads.
            pipe.read_exact(&mut rest)?;
            (version == Some(VERSION)).then(|| read(&rest)).flatten()
        }
        None => None,
    };
    let answer = match request.filter(Request::is_sound) {
        Some(request) => match take(request) {
            true => TAKEN,
            false => NOT_NOW,
        },
        None => {
            tracing::info!(?version, "what another copy asked is no request");
            REFUSED
        }
    };
    pipe.write_all(&[answer])?;
    // The end of the pipe would take the answer with it.
    pipe.sync_all()
}

/// The bytes of a request of the version `version`.
fn written(version: u32, request: &Request) -> Vec<u8> {
    let four = |number: usize| u32::try_from(number).unwrap_or(u32::MAX).to_le_bytes();
    let mut rest = request.until.to_le_bytes().to_vec();
    rest.extend(four(request.paths.len()));
    for path in &request.paths {
        let units: Vec<u16> = path.as_os_str().encode_wide().collect();
        rest.extend(four(units.len()));
        rest.extend(units.into_iter().flat_map(u16::to_le_bytes));
    }
    [&version.to_le_bytes()[..], &four(rest.len()), &rest].concat()
}

/// The request in the rest of one; none where a count does not fit it.
fn read(rest: &[u8]) -> Option<Request> {
    let rest = &mut &*rest;
    let until = u64::from_le_bytes(cut(rest, 8)?.try_into().ok()?);
    let count = usize::try_from(number(rest)?).ok()?;
    if count > PATHS {
        return None;
    }
    let mut paths = Vec::with_capacity(count);
    for _ in 0..count {
        let length = usize::try_from(number(rest)?).ok()?.checked_mul(2)?;
        let units = cut(rest, length)?.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
        paths.push(PathBuf::from(OsString::from_wide(&units)));
    }
    rest.is_empty().then_some(Request {
        until,
        paths,
        token: None,
    })
}

fn cut<'a>(rest: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (cut, left) = rest.split_at_checked(length)?;
    *rest = left;
    Some(cut)
}

fn number(rest: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(cut(rest, 4)?.try_into().ok()?))
}

fn is(error: &io::Error, code: u32) -> bool {
    error.raw_os_error().and_then(|raw| u32::try_from(raw).ok()) == Some(code)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The text of an SID.
fn text(sid: PSID) -> Option<String> {
    let mut text = null_mut();
    // SAFETY: the callers' SID is whole and lives through the call, as `text` does.
    if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
        return None;
    }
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
fn own_sid() -> Option<String> {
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
            // Cut short; a length over the limit; a count over what follows.
            let open = || channel.open().expect("it is served");
            open().write_all(&[1, 0, 0]).expect("written");
            let of = |rest: &[u8]| [&VERSION.to_le_bytes()[..], rest].concat();
            // As the start's rule does: the pipe is busy until its next instance waits.
            let ask = |request: &[u8]| loop {
                match channel.ask(request) {
                    Given::NotNow => std::thread::sleep(PAUSE),
                    given => return given,
                }
            };
            assert_eq!(ask(&of(&[0xFF; 4])), Given::Refused);
            let counted = [&[12, 0, 0, 0][..], &[0; 8], &[0xFF; 4]].concat();
            assert_eq!(ask(&of(&counted)), Given::Refused);
            let relative = Request {
                until: u64::MAX,
                paths: vec![PathBuf::from("a.pdf")],
                token: None,
            };
            assert_eq!(ask(&written(VERSION, &relative)), Given::Refused);
            let later = written(VERSION + 1, &Request::default());
            assert_eq!(ask(&later), Given::Refused);
        });
    }
}
