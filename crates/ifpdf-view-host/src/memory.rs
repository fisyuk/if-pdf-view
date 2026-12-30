//! The test host "in memory", shipped with the contract:
//! documents kept in memory with every version and its [`Digest`], and calls for
//! the other side of a test, a host that writes meanwhile: [`MemoryHost::append_as_host`] (a
//! second writer, its version an addition) and [`MemoryHost::replace`] (a new upload, its
//! version no addition). Every version stays served, so [`Documents::describe_at`] and
//! [`Documents::read`] of an old version give it as it was. An unknown handle is
//! [`HostError::NotFound`].

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use crate::{
    Appended, At, Digest, DocumentInfo, Documents, Handle, HostError, InkDefinition, Resources,
    Stop, VersionTag,
};

/// The test host "in memory".
#[derive(Debug, Default)]
pub struct MemoryHost {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// The versions of each document by its handle's text, the current one last.
    docs: HashMap<String, Vec<Stored>>,
    /// The last number given to a handle or a version tag.
    next: u64,
    /// The ink definitions [`Resources::inks`] answers ([`MemoryHost::set_inks`]).
    inks: Vec<InkDefinition>,
}

/// A version: what is said of it, and its bytes.
#[derive(Debug)]
struct Stored {
    info: DocumentInfo,
    bytes: Vec<u8>,
}

impl State {
    /// Adds the version `bytes` of `doc`, an addition to `base` if given, as its current one.
    fn push(
        &mut self,
        doc: &Handle,
        bytes: Vec<u8>,
        base: Option<VersionTag>,
    ) -> Result<DocumentInfo, HostError> {
        self.next += 1;
        let version = VersionTag::new(format!("v{}", self.next));
        let versions = self.docs.get_mut(doc.as_str()).ok_or(HostError::NotFound)?;
        let display_name = versions
            .last()
            .map(|stored| stored.info.display_name.clone())
            .unwrap_or_default();
        let info = DocumentInfo {
            length: bytes.len() as u64,
            version,
            display_name,
            digest: Some(Digest::of(&bytes)),
            base,
        };
        versions.push(Stored {
            info: info.clone(),
            bytes,
        });
        Ok(info)
    }

    /// The current version of `doc`.
    fn current(&self, doc: &Handle) -> Result<&Stored, HostError> {
        self.docs
            .get(doc.as_str())
            .and_then(|versions| versions.last())
            .ok_or(HostError::NotFound)
    }

    /// The version `tag` of `doc`; a tag never given is [`HostError::Changed`].
    fn version(&self, doc: &Handle, tag: &VersionTag) -> Result<&Stored, HostError> {
        self.docs
            .get(doc.as_str())
            .ok_or(HostError::NotFound)?
            .iter()
            .find(|stored| stored.info.version == *tag)
            .ok_or(HostError::Changed)
    }
}

impl MemoryHost {
    pub fn new() -> MemoryHost {
        MemoryHost::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the ink definitions [`Resources::inks`] answers for any document, a handle of
    /// another host too: a test opens a file through the disk host and takes its inks from here.
    pub fn set_inks(&self, inks: Vec<InkDefinition>) {
        self.state().inks = inks;
    }

    /// Adds a document named `display_name` whose first version is `bytes`, and gives its
    /// handle.
    pub fn add(&self, display_name: impl Into<String>, bytes: &[u8]) -> Handle {
        let mut state = self.state();
        state.next += 2;
        let doc = Handle::new(format!("d{}", state.next - 1));
        let info = DocumentInfo {
            length: bytes.len() as u64,
            version: VersionTag::new(format!("v{}", state.next)),
            display_name: display_name.into(),
            digest: Some(Digest::of(bytes)),
            base: None,
        };
        let first = Stored {
            info,
            bytes: bytes.to_vec(),
        };
        state.docs.insert(doc.as_str().to_owned(), vec![first]);
        doc
    }

    /// The host writes an addition of its own to the current version of `doc`, as a second
    /// writer does: the new version names its base.
    pub fn append_as_host(&self, doc: &Handle, addition: &[u8]) -> Result<DocumentInfo, HostError> {
        let mut state = self.state();
        let current = state.current(doc)?;
        let base = current.info.version.clone();
        let mut bytes = current.bytes.clone();
        bytes.extend_from_slice(addition);
        state.push(doc, bytes, Some(base))
    }

    /// The host replaces `doc` with `bytes`, as a new upload does: the new version names no
    /// base.
    pub fn replace(&self, doc: &Handle, bytes: &[u8]) -> Result<DocumentInfo, HostError> {
        self.state().push(doc, bytes.to_vec(), None)
    }
}

impl Documents for MemoryHost {
    fn describe_at(&self, doc: &Handle, at: &At) -> Result<DocumentInfo, HostError> {
        let state = self.state();
        let stored = match at {
            At::Current => state.current(doc)?,
            At::Version(tag) => state.version(doc, tag)?,
        };
        Ok(stored.info.clone())
    }

    fn read(
        &self,
        doc: &Handle,
        version: &VersionTag,
        range: Range<u64>,
        stop: &Stop,
    ) -> Result<Vec<u8>, HostError> {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let state = self.state();
        let stored = state.version(doc, version)?;
        let start = usize::try_from(range.start).map_err(|_| HostError::Range)?;
        let end = usize::try_from(range.end).map_err(|_| HostError::Range)?;
        stored
            .bytes
            .get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or(HostError::Range)
    }

    fn append(
        &self,
        doc: &Handle,
        base: &VersionTag,
        addition: &[u8],
        stop: &Stop,
    ) -> Result<Appended, HostError> {
        if stop.is_stopped() {
            return Err(HostError::Stopped);
        }
        let mut state = self.state();
        let current = state.current(doc)?;
        if current.info.version != *base {
            return Err(HostError::Changed);
        }
        let mut bytes = current.bytes.clone();
        bytes.extend_from_slice(addition);
        let info = state.push(doc, bytes, Some(base.clone()))?;
        // Memory outlasts no loss of power.
        Ok(Appended {
            info,
            synced: false,
        })
    }
}

impl Resources for MemoryHost {
    fn inks(&self, _doc: &Handle) -> Result<Vec<InkDefinition>, HostError> {
        Ok(self.state().inks.clone())
    }
}
