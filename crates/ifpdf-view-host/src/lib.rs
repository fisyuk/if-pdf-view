//! The host contract of ifPDF View: the interfaces through which View reaches a host that keeps
//! its documents, the host "files on a disk" that View uses when it stands alone, the test host
//! "in memory" that ships with the contract, and the suite of the contract's rules that every
//! host runs in its own tests.
//!
//! It never depends on the engine or on another crate of View (G2): cargo allows one package per
//! `links` value in a build, and native crates of the engine declare `links`, so a host that linked
//! an engine-backed crate would take the engine at View's `rev`. It never names a particular host: a
//! host's own needs come as extension interfaces.
//!
//!
//!
//! - G1, the screen fence: only the crates of the window, `ifpdf-view` and `ifpdf-window`, of the page,
//!   `ifpdf-page`, and of the look with its widgets, `ifpdf-ui`, depend, in any way, on the toolkit,
//!   windowing, graphics, accessibility and menu packages (`masonry*`, `winit`, `wgpu`, `vello*`,
//!   `muda`, `accesskit*`); every other crate builds and tests with no display.
//! - G2, the contract stands alone: `ifpdf-view-host` depends on no engine crate and no other
//!   crate of View.
//! - G3, foreign types stay inside: no public item names a type of the toolkit, the graphics
//!   layer or the platform; types of `serde`, `serde_json` and `schemars` are the allowed data
//!   border.
//! - G4, lints and panics: no `unsafe`; outside tests no `unwrap`, `expect`, `panic!` or
//!   indexing that can panic; panics unwind, and the job and command borders catch them.
//!
//! The contract holds its version [`CONTRACT`], [`Documents`] with documents named at a version
//! and their digest, C2's loop [`append_rebuilt`], the host "files on a disk" ([`disk`]), the
//! test host "in memory" ([`memory`]), the suite ([`suite`]), the looks at a file that another
//! program may write ([`watch`]) and the files beside one on a disk ([`neighbors`]).
//!
//!
//!
//!
//! The rules of the contract; [`suite::check`] checks C1 and C2 on any host:
//! - C1, bytes of a version: [`Documents::read`] returns exactly the bytes of the range of the
//!   named version, or an error; a range past the end is [`HostError::Range`]; never fewer bytes
//!   and never bytes of another version. `describe_at(doc, At::Current)` gives the current
//!   version; `describe_at(doc, At::Version(tag))` gives that version if the host still serves
//!   it, else [`HostError::Changed`]; a version is read or described either as it was or not at
//!   all ([`HostError::Changed`]); a tag the host never gave is never `Ok`.
//!   [`DocumentInfo::digest`], when given, is the SHA-256 (FIPS 180-4) of exactly the version's
//!   bytes, [`Digest::of`]. A call under a right that expired or was withdrawn is
//!   [`HostError::Expired`], never [`HostError::Refused`]: View tells the person to reopen from
//!   the host.
//! - C2, an addition only: [`Documents::append`] makes a new version whose bytes are the base's
//!   bytes followed by the addition (an incremental update, ISO 32000-2, 7.5.6) and returns its
//!   [`DocumentInfo`], whose [`base`](DocumentInfo::base) names the base; a base that is not
//!   current is refused with [`HostError::Changed`] and nothing is written. A host gives `base`
//!   for every other version it knows to be an addition to an earlier one (its own remarks) and
//!   `None` for a version that is not (a new upload). A writer refused with
//!   [`HostError::Changed`] rebuilds its addition on the current version only if the current
//!   version descends from the one it built on through `base` links, and otherwise gives up: a
//!   remark made on one document never lands on a replaced one. [`append_rebuilt`] is that loop;
//!   what the addition holds is the remark crate's, over the engine's object-level incremental
//!   save. The call hears its [`Stop`] until the first byte is written, [`HostError::Stopped`] with
//!   nothing written, and from there runs to its end; [`Appended::synced`] says whether the bytes are
//!   known to outlast a loss of power. A write that fails leaves the base as it was, or is
//!   [`HostError::Torn`].
//! - C3, blocking, on View's threads: every method may block. View calls a host only from
//!   threads of its own (its jobs), never from a thread the host gave it (a callback, the host's
//!   runtime); several jobs may call at once (`Send + Sync`). The contract has no call into View.
//!   No async runtime is part of it.
//! - C4, nothing of a host in View: no name, address or data form of a particular host appears
//!   in this crate; a host's own needs come as extension interfaces by name (`Host::interface`,
//!   when `Host` is coded). The contract names no kind of work on a file: View adds remarks
//!   (C2); any other new version is made outside View (a host's own work, which a host command
//!   may start; an extension's, a later minor) and View only shows it.
//! - C5, versions: a breaking change raises `minor` before 1.0 and `major` from it. In process a
//!   host compiles against one version of the crate, [`CONTRACT`].

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest as _, Sha256};

pub mod disk;
pub mod memory;
pub mod neighbors;
mod resources;
pub mod suite;
pub mod watch;

pub use resources::{InkClass, InkDefinition, Resources, Tint};

/// The version of this contract (C5): 0.2 asks an implementer of 0.1 for
/// [`Documents::describe_at`]. 0.3 asks one of 0.2 for three things of [`Documents::append`]: to hear
/// its [`Stop`] while it waits and up to its first byte, never after it; to answer [`Appended`], with
/// `synced` only where the host knows it; and to tell a failed write that could not be taken back as
/// [`HostError::Torn`], not as [`HostError::Io`], after which the base must be as it was.
pub const CONTRACT: Version = Version { major: 0, minor: 3 };

/// A version of the contract (C5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

/// A document of a host: opaque to View, chosen by the host, never parsed and never a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle(String);

impl Handle {
    /// A handle with the host's own text.
    pub fn new(text: impl Into<String>) -> Handle {
        Handle(text.into())
    }

    /// The host's text of the handle; View never reads it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The version of a document's bytes: opaque to View, chosen by the host.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VersionTag(String);

impl VersionTag {
    /// A tag with the host's own text.
    pub fn new(text: impl Into<String>) -> VersionTag {
        VersionTag(text.into())
    }

    /// The host's text of the tag; View only compares tags.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The SHA-256 (FIPS 180-4) of a version's bytes (C1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    /// The digest of `bytes`, as a host and View compute it alike.
    pub fn of(bytes: &[u8]) -> Digest {
        Digest(Sha256::digest(bytes).into())
    }
}

/// Which version of a document a call names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum At {
    /// The version that is current when the host answers.
    Current,
    /// The version with this tag.
    Version(VersionTag),
}

/// What a host says of a version of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentInfo {
    /// The length of the version's bytes.
    pub length: u64,
    pub version: VersionTag,
    /// The name a person sees, in no particular form.
    pub display_name: String,
    /// The digest of the version's bytes, where the host has one (C1).
    pub digest: Option<Digest>,
    /// The version this one adds to: this version is the bytes of `base` followed by an
    /// addition; `None` for a version that is not an addition, such as a new upload (C2).
    pub base: Option<VersionTag>,
}

/// What an append made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appended {
    pub info: DocumentInfo,
    /// The host knows that the bytes outlast a loss of power. `false`: they are written, and no more
    /// is known.
    pub synced: bool,
}

/// The documents of a host: bytes of a version read by ranges, a new version only by an
/// addition (C1, C2). Every method may block (C3).
pub trait Documents: Send + Sync {
    /// The version `at` of `doc` (C1): [`At::Current`] gives the current version;
    /// [`At::Version`] gives that version if the host still serves it, else
    /// [`HostError::Changed`]; a tag the host never gave is never `Ok`.
    fn describe_at(&self, doc: &Handle, at: &At) -> Result<DocumentInfo, HostError>;

    /// The current version of `doc`.
    fn describe(&self, doc: &Handle) -> Result<DocumentInfo, HostError> {
        self.describe_at(doc, &At::Current)
    }

    /// The bytes of `range` of the version `version` of `doc` (C1); [`HostError::Stopped`] once
    /// `stop` is set.
    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError>;

    /// A new version of `doc`: the bytes of `base` followed by `addition` (C2); `base` not
    /// current is [`HostError::Changed`], and nothing is written. Never of a document whose PDF an
    /// extension made of `doc`: the offsets of the addition would be of another file.
    ///
    /// `stop` is heard up to the first byte: [`HostError::Stopped`], nothing written. After it the
    /// append runs to its end.
    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
        stop: &Stop,
    ) -> Result<Appended, HostError>;
}

/// The most `base` links [`append_rebuilt`] follows from the current version back to the one
/// it built on.
const LINKS: usize = 16;

/// C2's loop, for a writer whose addition depends on its base (a remark's offsets): at most
/// `attempts` times, [`HostError::Stopped`] once `stop` is set, describe the current version,
/// give up with [`HostError::Changed`] unless it is `built_on` or descends from it through
/// `base` links (at most 16, older ones by [`Documents::describe_at`] with [`At::Version`]),
/// build the addition for it, append; [`HostError::Changed`] on the append starts the next
/// attempt. The builder's own error is returned as it is, at once; the loop's refusals come as
/// `E::from(HostError)`. So a remark made on one document never lands on a replaced one, and a
/// host that keeps writing ends the loop with [`HostError::Changed`] after `attempts` builds.
/// `attempts` 0 is [`HostError::Changed`] with no build. Never for a document whose PDF an extension
/// made, as [`Documents::append`].
pub fn append_rebuilt<E: From<HostError>>(
    docs: &dyn Documents,
    doc: &Handle,
    built_on: &VersionTag,
    attempts: u32,
    stop: &Stop,
    build: &mut dyn FnMut(&DocumentInfo) -> Result<Vec<u8>, E>,
) -> Result<Appended, E> {
    for _ in 0..attempts {
        if stop.is_stopped() {
            return Err(HostError::Stopped.into());
        }
        let current = docs.describe(doc)?;
        if !descends(docs, doc, &current, built_on)? {
            return Err(HostError::Changed.into());
        }
        let addition = build(&current)?;
        match docs.append(doc, &current.version, &addition, stop) {
            Err(HostError::Changed) => {}
            result => return result.map_err(E::from),
        }
    }
    Err(HostError::Changed.into())
}

/// Whether `current` is `built_on` or descends from it through at most [`LINKS`] `base` links;
/// an older version the host no longer serves ends the walk with `false`.
fn descends(
    docs: &dyn Documents,
    doc: &Handle,
    current: &DocumentInfo,
    built_on: &VersionTag,
) -> Result<bool, HostError> {
    if current.version == *built_on {
        return Ok(true);
    }
    let mut base = current.base.clone();
    for _ in 0..LINKS {
        match base {
            None => return Ok(false),
            Some(tag) if tag == *built_on => return Ok(true),
            Some(tag) => match docs.describe_at(doc, &At::Version(tag)) {
                Ok(older) => base = older.base,
                Err(HostError::Changed) => return Ok(false),
                Err(error) => return Err(error),
            },
        }
    }
    Ok(false)
}

/// A refusal of a host.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// No such document.
    NotFound,
    /// The version named is not the current one.
    Changed,
    /// The range is not inside the version's bytes.
    Range,
    /// The host does not offer this.
    NotOffered,
    /// The host refused, with its reason.
    Refused(String),
    /// The caller's [`Stop`] was set.
    Stopped,
    /// Input or output failed, with the system's message.
    Io(String),
    /// The right to the document expired or was withdrawn: the person reopens it from the host
    /// (C1).
    Expired,
    /// A write failed and could not be taken back, with the system's message: the document keeps a
    /// part of the addition after the base's bytes (C2).
    Torn(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostError::NotFound => write!(f, "host.not_found: no such document"),
            HostError::Changed => write!(f, "host.changed: the version is not the current one"),
            HostError::Range => write!(f, "host.range: the range is not inside the document"),
            HostError::NotOffered => write!(f, "host.not_offered: the host does not offer this"),
            HostError::Refused(why) => write!(f, "host.refused: {why}"),
            HostError::Stopped => write!(f, "host.stopped: the call was stopped"),
            HostError::Io(why) => write!(f, "host.io: {why}"),
            HostError::Expired => write!(
                f,
                "host.expired: the right to the document ended; reopen it from the host"
            ),
            HostError::Torn(why) => {
                write!(
                    f,
                    "host.torn: a part of the addition is left in the document: {why}"
                )
            }
        }
    }
}

impl std::error::Error for HostError {}

/// The stop flag of a call: the caller keeps a clone and sets it from any thread; clones share
/// one flag.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    /// An unset flag.
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Sets the flag.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
