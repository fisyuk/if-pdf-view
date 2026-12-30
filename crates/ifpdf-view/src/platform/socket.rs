//! The channel between two copies of a program on macOS, only for a program with parameters of its
//! own ([`crate::App::parameter`]): the system itself gives a running program its files, and never a
//! value. A Unix socket in the program's state folder; the running copy is the one that holds the
//! lock on the file beside it, which the system lets go when the process ends in any way. What goes
//! through is [`crate::copies::bytes`].

#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustix::fs::{FlockOperation, flock};

use crate::Identity;
use crate::copies::bytes::{self, One};
use crate::copies::{BOUND, Claimed, Given, PAUSE, Request, build};

/// The longest path of a socket (`sun_path`, `man 4 unix`: 104 bytes with the zero).
const PATH: usize = 103;

unsafe extern "C" {
    /// `man 3 getpeereid`: the user and the group of the socket's other end.
    fn getpeereid(socket: i32, user: *mut u32, group: *mut u32) -> i32;
}

/// Where the running copy listens.
#[derive(Clone, Debug)]
pub(crate) struct Channel {
    socket: PathBuf,
    /// Its holder is the running copy.
    lock: PathBuf,
    /// How long the running copy waits for one that asks, at each read and write.
    wait: Duration,
}

/// The socket and the lock. What is asked before [`Claim::serve`] waits.
#[derive(Debug)]
pub(crate) struct Claim {
    listener: UnixListener,
    lock: File,
    wait: Duration,
}

impl Channel {
    /// Of the program `identity` in its state folder.
    pub(crate) fn of(identity: &Identity, state: Option<&Path>) -> Option<Channel> {
        let name = |ending: &str| format!("copy-{}.{ending}", build(identity));
        Some(Channel {
            socket: state?.join(name("sock")),
            lock: state?.join(name("lock")),
            wait: BOUND,
        })
    }

    pub(crate) fn claim(&self) -> Claimed<Claim> {
        match self.listen() {
            Ok(claim) => Claimed::Mine(claim),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Claimed::Another,
            Err(error) => {
                tracing::warn!(%error, "no socket: every start has its own window");
                Claimed::NoChannel
            }
        }
    }

    /// The lock and the socket; `WouldBlock`: another copy has them.
    fn listen(&self) -> io::Result<Claim> {
        if self.socket.as_os_str().len() > PATH {
            return Err(io::Error::new(ErrorKind::InvalidInput, "too long a path"));
        }
        if let Some(folder) = self.lock.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false).mode(0o600);
        let lock = options.open(&self.lock)?;
        flock(&lock, FlockOperation::NonBlockingLockExclusive)?;
        // Of a copy that is no more: nobody else has the lock.
        match std::fs::remove_file(&self.socket) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(Claim {
            listener: UnixListener::bind(&self.socket)?,
            lock,
            wait: self.wait,
        })
    }

    /// The channel if it is free now: a socket has no queue.
    pub(crate) fn queue(&self) -> Option<Claim> {
        match self.claim() {
            Claimed::Mine(claim) => Some(claim),
            Claimed::Another | Claimed::NoChannel => None,
        }
    }

    /// Gives the request to the running copy and waits for its answer.
    pub(crate) fn give(&self, request: &Request) -> Given {
        self.ask(&bytes::written(request))
    }

    fn ask(&self, request: &[u8]) -> Given {
        let stream = match UnixStream::connect(&self.socket) {
            Ok(stream) => stream,
            Err(error)
                if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) =>
            {
                return Given::Gone;
            }
            Err(error) => {
                tracing::warn!(%error, "the running copy cannot be asked");
                return Given::Refused;
            }
        };
        if !is_of_this_user(&stream) {
            tracing::warn!("the socket is of another user");
            return Given::Refused;
        }
        bytes::ask(&stream, request)
    }
}

impl Claim {
    /// Answers every request from now on: by what `take` says, whether the files are taken; one with
    /// a value for a parameter not `named` is refused. Each connection has a thread of its own, so
    /// one that is silent holds up only itself, and not for good.
    pub(crate) fn serve(
        self,
        named: Vec<&'static str>,
        take: impl Fn(Request) -> bool + Send + Sync + 'static,
    ) {
        let take = Arc::new((named, take));
        let work = move || {
            let Claim {
                listener,
                lock: _lock,
                wait,
            } = self;
            let served = Arc::default();
            loop {
                One::wait(&served);
                let stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) => {
                        tracing::info!(%error, "another copy is not heard");
                        std::thread::sleep(PAUSE);
                        continue;
                    }
                };
                let (take, one) = (take.clone(), One::of(&served));
                let thread = std::thread::Builder::new().name("another copy".to_string());
                let thread = thread.spawn(move || {
                    let _one = one;
                    let (named, take) = &*take;
                    if !is_of_this_user(&stream) {
                        tracing::warn!("another user asked");
                        return;
                    }
                    let answered = (stream.set_read_timeout(Some(wait)))
                        .and_then(|()| stream.set_write_timeout(Some(wait)))
                        .and_then(|()| bytes::answer(&stream, named, take));
                    if let Err(error) = answered {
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

/// Whether the socket's other end is a process of this process's own user.
fn is_of_this_user(stream: &UnixStream) -> bool {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the socket is open, and both numbers outlive the call.
    let known = unsafe { getpeereid(stream.as_raw_fd(), &raw mut user, &raw mut group) };
    known == 0 && user == rustix::process::geteuid().as_raw()
}


#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::io::Write as _;
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;
    use crate::copies::tests::{LONG, shared};
    use crate::copies::{GRACE, Start};

    /// A channel in a folder of its own, deleted with it.
    struct Own(Channel, PathBuf);

    impl Own {
        fn new(name: &str) -> Own {
            let folder = format!("ifpdf-copy-{}-{name}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            std::fs::create_dir(&folder).expect("a new folder");
            let identity = Identity::new("acme-proof", "Acme Proof", "1.2.3");
            let channel = Channel::of(&identity, Some(&folder)).expect("a channel");
            Own(channel, folder)
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    #[test]
    fn eight_starts() {
        shared::eight_starts(&Own::new("eight").0);
    }

    #[test]
    fn a_hung_copy() {
        shared::a_hung_copy(&Own::new("hung").0);
    }

    #[test]
    fn a_copy_that_ends() {
        shared::a_copy_that_ends(&Own::new("ends").0);
    }

    #[test]
    fn after_no_request() {
        let own = Own::new("wrong");
        let channel = &own.0;
        let name = PathBuf::from(OsString::from_vec(b"/tmp/\xFF.pdf".to_vec()));
        shared::after_no_request(channel, name, || {
            let mut cut = UnixStream::connect(&channel.socket).expect("it is served");
            cut.write_all(&[1, 0, 0]).expect("written");
            shared::wrong_bytes(|request| channel.ask(request));
        });
    }

    #[test]
    fn a_start_with_values() {
        shared::a_start_with_values(&Own::new("values").0);
    }

    /// What a killed copy leaves keeps no start from being the running copy.
    #[test]
    fn after_a_copy_that_was_killed() {
        let own = Own::new("killed");
        let channel = &own.0;
        drop(UnixListener::bind(&channel.socket).expect("a socket"));
        File::create(&channel.lock).expect("a lock file");
        let taken = Arc::default();
        let Claimed::Mine(claim) = channel.claim() else {
            panic!("not the running copy");
        };
        shared::serve(claim, &taken);
        let start = shared::begin(channel, (LONG, GRACE), PathBuf::from("/a.pdf"));
        assert!(matches!(start, Start::Given), "{start:?}");
    }

    #[test]
    fn too_long_a_path() {
        let mut own = Own::new("long");
        let long = own.1.join("a".repeat(PATH));
        own.0.socket = long.join("copy-dev.sock");
        own.0.lock = long.join("copy-dev.lock");
        assert!(matches!(own.0.claim(), Claimed::NoChannel));
    }

    /// One that connected and is silent holds up nobody else. The time to read is far over the
    /// start's, or the copy would let the silent one go in time.
    #[test]
    fn beside_a_silent_one() {
        let mut own = Own::new("silent");
        own.0.wait = LONG;
        let channel = &own.0;
        let Claimed::Mine(claim) = channel.claim() else {
            panic!("not the running copy");
        };
        shared::serve(claim, &Arc::default());
        let silent = UnixStream::connect(&channel.socket).expect("it is served");
        let start = shared::begin(channel, (BOUND, GRACE), PathBuf::from("/a.pdf"));
        assert!(matches!(start, Start::Given), "{start:?}");
        drop(silent);
    }
}
